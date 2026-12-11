//! The certification suite of decision 47 (design v2, section 6), on the rigged replay of the
//! ca-canary base.
//!
//! Each test plays Rholang deploys and certifies them by rigged replay, as a validator replays a
//! block (`support::certify`). The tests cover these properties:
//!
//! | Test | Property |
//! |---|---|
//! | `space_rigged_replay_equal_{hashmap,pathmap,array,vector}` | Every one of the 24 families plays without error, and rigged replay reproduces play: the error codes, the cost, each COMM event of the log and the post-state root. The programs store, park, fire on both sides, peek (Rule E), send and receive persistently, join, deliver by prefix (PathMap) and allocate in `use` (Array, Vector). |
//! | `space_native_handle_calls_after_factory` | After the factory, the handle calls `produce`, `qualifier` and `config` deliver their results, and rigged replay reproduces the play. |
//! | `space_native_persistent_reoffer_replays` | A persistent element that a send offers again in flight (decision 30, DV-3) fires a take and a peek, and rigged replay reproduces the play. |
//! | `space_native_vectordb_replay_equal` | P6 step 5 and decisions 93 and 101: every query shape of `hashmap:vectordb` and `vector:vectordb` that a source program can write plays, and rigged replay reproduces the play, on each runtime of `RACING_WORKERS`, where 0 is the current-thread runtime. In a chain that stores the records first, a list receive of two fires at once in exactly two COMMs over `[D]`, each with one record: the bind carries the list, and `K_retire` takes the other member (rule CR-13). No COMM consumes over `[D; m]`. In the LM-b chain, the waiters park first, and the lists of LM-b (CE-1, CE-2) fire through an offer: each waiter parks one consume over `[D]`, and exactly one COMM of the removals consumes it, with one record. |
//! | `space_native_vectordb_cascade_carries_at_the_cap` | P6 step 5 and decision 93: three deploys store `img` and the documents, park the list waiters, and remove `img`. The cascade has more fires than one transaction holds, so the settle job of the receive carries the other fires. On each runtime of `RACING_WORKERS`, where 0 is the current-thread runtime, every play delivers each output in the same number of space COMMs, and rigged replay reproduces it. `reified_vectordb.rs` observes the stop at the round cap directly. |
//! | `space_native_vectordb_errors_reproduce` | P6 step 5: `CapacityExceeded` and `DimensionMismatch` abort the deploy in play, and rigged replay reproduces the failure. |
//! | `space_native_nested_allocations_replay` | P9 step 2: on an Array and a Vector space, two deploys with one `new` in a `use` block each, and one deploy with two nested `new`s, play and certify. After each deploy, the allocator channel holds one record. |
//! | `space_racing_replay_{agrees_with_play,completes_every_row}` | Decisions 92, 93 and 156: one test for each of the invariants Agreement and ExactRows of `RiggedSpaceReplayOrder.tla`. Nine families race the space transactions of one or two spaces on each runtime of `RACING_WORKERS`, where 0 is the current-thread runtime, three runs each. Each run certifies its own play. Non-vacuity: some family shows two log orders, and some run fails at an occupied cell. |
//!
//! The racing properties cover the order of the space transactions in rigged replay. Racing
//! evaluation decides the order of parallel operations in each play (DR-132), so each test
//! certifies a play against its own replay (decision 93).

#[path = "support/mod.rs"]
mod support;

use std::collections::{BTreeMap, BTreeSet};

use models::rust::space_factory_urn::SpaceQualifier;
use rholang::rust::interpreter::reified::costs::FIRE_ROUND_CAP;
use rholang::rust::interpreter::spaces::allocator;
use rholang::rust::interpreter::spaces::namespace::{self, ReifiedId};
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::trace::event::{Consume, Event, IOEvent, COMM};
use support::certify::{
    assert_reproduces, certify, fresh_play, logged_space_channels, space_event, verdict,
    Certification, Chain, Played, AMPLE_LIMIT, OUT,
};
use support::family_programs::{space_program, Profiles, VECTORDB_DISCIPLINE};
use support::kind_kit::{check_play, check_play_replay, delivers};

// ─── Programs ──────────────────────────────────────────────────────────────────────────────────

// The family programs moved to `support::family_programs` (P7), so the P7 suites play them too.

// ─── 24 families ───────────────────────────────────────────────────────────────────────────────

/// Changed by decision 146: plays the program of each plain family of the store row `store` and
/// certifies the play. The kind kit holds the check (`kind_kit::check_play_replay`).
async fn check_outer(store: &str) {
    for profile in Profiles::built_in().plain_on(store) {
        check_play_replay(&profile, SpaceQualifier::Default).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn space_rigged_replay_equal_hashmap() { check_outer("hashmap").await }

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn space_rigged_replay_equal_pathmap() { check_outer("pathmap").await }

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn space_rigged_replay_equal_array() { check_outer("array").await }

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn space_rigged_replay_equal_vector() { check_outer("vector").await }

// ─── Handle calls ──────────────────────────────────────────────────────────────────────────────

/// After the factory, the handle calls `produce`, `qualifier` and `config` deliver their results,
/// and rigged replay reproduces the play.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn space_native_handle_calls_after_factory() {
    let term = space_program(
        "rho:space:hashmap:queue",
        "\"default\"",
        r#"for (@r <- space!?("produce", *a, [1])) {
  for (@q <- space!?("qualifier")) {
    for (@config <- space!?("config")) {
      out!(["produced", r]) | out!(["qualifier", q]) | out!(["outer", config.get("outer")]) |
      for (@x <- a) { out!(["took", x]) }
    }
  }
}"#,
    );
    check_play("handle calls", &term, &[
        "produced",
        "qualifier",
        "outer",
        "took",
    ])
    .await;
}

// ─── Retries ───────────────────────────────────────────────────────────────────────────────────

/// A persistent element that a send offers again in flight (decision 30, DV-3) fires a take and
/// a peek, and rigged replay reproduces the play.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn space_native_persistent_reoffer_replays() {
    let term = space_program(
        "rho:space:hashmap:bag",
        "\"default\"",
        r#"for (@z <- b) { out!(["take", z]) } |
for (@w <<- b) { out!(["peek", w]) } |
new go in { go!(Nil) | for (_ <- go) { b!!(7) } }"#,
    );
    check_play("persistent re-offer", &term, &["take", "peek"]).await;
}

// ─── Runtimes ──────────────────────────────────────────────────────────────────────────────────

// Changed by decision 111: 0 workers give the current-thread runtime, as in the base.
/// The runtime of a racing test: the current-thread runtime for 0 workers, else a multi-thread
/// runtime with `workers` worker threads (decisions 93 and 111).
fn racing_runtime(workers: usize) -> tokio::runtime::Runtime {
    match workers {
        0 => tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("a current-thread racing runtime"),
        _ => tokio::runtime::Builder::new_multi_thread()
            .worker_threads(workers)
            .enable_all()
            .build()
            .expect("a racing runtime"),
    }
}

// ─── VectorDB (P6, step 5) ─────────────────────────────────────────────────────────────────────

/// The VectorDB families (P6).
const VECTORDB_FAMILIES: [&str; 2] = ["rho:space:hashmap:vectordb", "rho:space:vector:vectordb"];

/// The constructor of a VectorDB space of two dimensions with the default metric `cosine`.
const VECTORDB_CTOR: &str = r#""default"; capacity=16, dimensions=2"#;

/// The single-collection query shapes of a VectorDB space that a source program can write
/// (design v3 4.4 and 4.5): single mode, a peek, a threshold, a radius over a persistent record,
/// and a list of all records with scores. Changed by decision 146: the row of the VectorDB
/// discipline holds the text (`family_programs::VECTORDB_DISCIPLINE`).
const VECTORDB_SINGLE: &str = VECTORDB_DISCIPLINE.part.source;

/// The labels that [`VECTORDB_SINGLE`] delivers.
const VECTORDB_SINGLE_LABELS: &[&str] = VECTORDB_DISCIPLINE.part.certain;

// Changed by decision 101 (C5.4): a list receive binds one record over `[D]` and retires the
// other member with `K_retire` (rule CR-13), so no COMM consumes over `[D; 2]`.
/// The grouped query shapes: a join whose binds have queries of their own, a persistent receive,
/// and a list of two. The list delivers in every racing order. It fires at once, in one bind
/// over `[D]` and one `K_retire` over `[D]` (decision 101, rule CR-13), or through an offer. The
/// shapes of [`VECTORDB_SINGLE`] and these shapes are two deploys.
const VECTORDB_GROUPS: &str = r#"for (@p <- c ~ ([1.0, 0.0]) & @q <- d ~ ([0.0, 1.0])) { out!(["join", p, q]) } |
c!([1.0, 0.0]) | d!([0.0, 1.0]) |
e!([1.0, 0.0]) | e!([0.8, 0.6]) | e!([0.0, 1.0]) |
for (f <- space!?("gensym")) { for (@v <= f) { out!(["each", v]) } | f!([1.0, 0.0]) | f!([0.0, 1.0]) } |
new go in { go!(Nil) | for (_ <- go) {
  for (@list <- e ~ ([1.0, 0.0]; k=2, scores=true)) { out!(["list", list]) }
} }"#;

/// The labels that [`VECTORDB_GROUPS`] delivers.
const VECTORDB_GROUP_LABELS: [&str; 3] = ["join", "each", "list"];

/// The paths of LM-b (decision 66) as one program. CE-1: a list waiter refuses the list `[x1]`
/// and parks, and a later send `x2` fires it with the incoming datum, and `x1` leaves through
/// `K_retire`. CE-2: a list waiter refuses `[img, doc]` and parks, and a later receive removes
/// `img`, so LIST-CASCADE fires the waiter with `[doc, doc]`. In one deploy, racing evaluation
/// decides whether each waiter parks first, and every order delivers each label. The chain of
/// [`LMB_RECORDS`], [`LMB_WAITERS`] and [`LMB_REMOVALS`] fixes the order of LM-b.
const VECTORDB_LIST_PATHS: &str = r#"a!([1.0, 0.0]) |
for (@[p, q] <- a ~ ([1.0, 0.0]; k=2)) { out!(["pair", p, q]) } |
b!("img"; embedding=[10.0, 1.0]) | b!("doc"; embedding=[10.0, 2.0]) | b!("doc"; embedding=[10.0, 3.0]) |
for (@["doc", "doc"] <- b ~ ([1.0, 0.0]; k=2)) { out!(["docs", 2]) } |
new go in { go!(Nil) | for (_ <- go) {
  a!([1.0, 0.5]) |
  for (@"img" <- b ~ ([1.0, 0.0])) { out!(["img", 1]) }
} }"#;

/// The labels that [`VECTORDB_LIST_PATHS`] delivers.
const VECTORDB_LIST_LABELS: [&str; 3] = ["pair", "docs", "img"];

/// The number of list waiters of the cap chain ([`cap_waiters`]): more cascade fires than one
/// transaction holds.
const CAP_WAITERS: usize = FIRE_ROUND_CAP + 6;

// The deduction of `space_native_vectordb_cascade_carries_at_the_cap` needs more outputs than
// one transaction fires.
const _: () = assert!(CAP_WAITERS + 1 > FIRE_ROUND_CAP);

/// The stash of the cap chain of `space_native_vectordb_cascade_carries_at_the_cap`.
const CAP_STASH: &str = "rrs-native-cap";

/// The constructor of the space of the cap chain, with room for `img` and every document.
const CAP_CTOR: &str = r#""default"; capacity=200, dimensions=2"#;

/// The records of the cap chain as one deploy: `img` and [`CAP_WAITERS`] documents on `a`.
fn cap_records() -> String {
    let mut records = String::with_capacity((CAP_WAITERS + 1) * 48);
    records.push_str(r#"a!("img"; embedding=[10.0, 0.0])"#);
    for index in 1..=CAP_WAITERS {
        records.push_str(&format!(r#" | a!("doc"; embedding=[10.0, {index}.0])"#));
    }
    records
}

/// The list waiters of the cap chain as one deploy: [`CAP_WAITERS`] receives of `[doc]`, which
/// refuse `[img]` and park.
fn cap_waiters() -> String {
    (0..CAP_WAITERS)
        .map(|index| {
            format!(r#"for (@["doc"] <- a ~ ([1.0, 0.0]; k=1)) {{ out!(["cascade", {index}]) }}"#)
        })
        .collect::<Vec<_>>()
        .join(" |\n")
}

/// The removal of the cap chain as one deploy: the receive of `img`. LIST-CASCADE then fires one
/// waiter for each document.
const CAP_REMOVAL: &str = r#"for (@"img" <- a ~ ([1.0, 0.0])) { out!(["img", 0]) }"#;

/// A deploy that creates a space of the family `urn` with the constructor `ctor`, stores the
/// handle and the names `a` and `b` on the public channel `stash`, and runs `state`.
fn stashing(urn: &str, ctor: &str, stash: &str, state: &str) -> String {
    space_program(
        urn,
        ctor,
        &format!(r#"@"{stash}"!(*space, *a, *b) | {state}"#),
    )
}

/// A deploy that runs `body` over the handle `space` and the names `a` and `b` on the public
/// channel `stash`. The values on `out` go to the public channel [`OUT`].
fn with_stash(stash: &str, body: &str) -> String {
    format!(
        r#"new out in {{
  for (space, a, b <<- @"{stash}") {{
    {body}
  }} |
  for (@value <= out) {{ @"{OUT}"!(value) }}
}}"#
    )
}

/// The number of the COMMs of `played` on its space channels.
fn space_comms(played: &Played) -> usize {
    let space = logged_space_channels(played);
    played
        .log
        .iter()
        .filter(|event| matches!(event, Event::Comm(_)) && space_event(event, &space))
        .count()
}

/// Added by rule R0 of the replay design: the number of the COMMs of `played` whose consume is on
/// a config channel `C(sid)` alone. These are the anchors of the space jobs of the deploy.
fn config_comms(played: &Played) -> usize {
    let config: BTreeSet<Blake2b256Hash> = logged_space_channels(played)
        .into_iter()
        .filter(|(_, channel)| {
            matches!(
                namespace::reified_id_of(channel),
                Some(ReifiedId::Config(_))
            )
        })
        .map(|(hash, _)| hash)
        .collect();
    played
        .log
        .iter()
        .filter(|event| match event {
            Event::Comm(comm) => {
                matches!(comm.consume.channel_hashes.as_slice(), [hash] if config.contains(hash))
            }
            Event::IoEvent(_) => false,
        })
        .count()
}

/// Checks that the deploy `played` parks its waiters: it fails nothing, delivers nothing, and
/// fires no space operation.
fn assert_parks(label: &str, played: &Played) {
    assert!(
        played.result.errors.is_empty(),
        "{label}: {:?}",
        played.result.errors
    );
    assert!(
        played.outputs.is_empty(),
        "{label}: a waiter delivers: {:?}",
        played.outputs
    );
    assert_eq!(space_comms(played), 0, "{label}: a waiter fires");
}

/// True when some COMM of `log` consumes from one channel two times or more: the list fire over
/// `[D; m]` of a receive before decision 101 (design v3 4.4). Rule CR-13 removed that shape, so
/// [`assert_list_fire`] checks that no such COMM occurs.
fn has_list_comm(log: &[Event]) -> bool {
    log.iter().any(|event| match event {
        Event::Comm(comm) => {
            let hashes = &comm.consume.channel_hashes;
            hashes.len() >= 2 && hashes.iter().all(|hash| *hash == hashes[0])
        }
        Event::IoEvent(_) => false,
    })
}

/// Added by decision 101 (C5.4): the hashes of the data channels that the logs of `plays` name:
/// their space channels that decode as `ReifiedId::Data`.
fn data_hashes(plays: &[Played]) -> BTreeSet<Blake2b256Hash> {
    plays
        .iter()
        .flat_map(logged_space_channels)
        .filter(|(_, channel)| {
            matches!(namespace::reified_id_of(channel), Some(ReifiedId::Data(..)))
        })
        .map(|(key, _)| key)
        .collect()
}

/// Added by decision 101 (C5.4): the COMMs of `played` that consume over one data channel of
/// `data`, in the order of the log.
fn data_comms<'a>(played: &'a Played, data: &BTreeSet<Blake2b256Hash>) -> Vec<&'a COMM> {
    played
        .log
        .iter()
        .filter_map(|event| match event {
            Event::Comm(comm) => match comm.consume.channel_hashes.as_slice() {
                [channel] if data.contains(channel) => Some(comm),
                _ => None,
            },
            Event::IoEvent(_) => None,
        })
        .collect()
}

/// Added by decision 101 (C5.4, rule CR-13): checks the fire of the list receive of the list
/// chain `lists`, which plays [`LIST_RECORDS`] and then [`LIST_RECEIVE`]. The receive of two
/// fires at once in exactly two COMMs over the data channel `[D]` of its collection. Each COMM
/// takes one record, and the two records differ: the bind takes the first member, which carries
/// the list, and `K_retire` takes the other member. No COMM consumes over `[D; m]`
/// ([`has_list_comm`]).
fn assert_list_fire(label: &str, lists: &[Played]) {
    let data = data_hashes(lists);
    let list = lists.last().expect("the list chain plays its receive");
    assert!(
        !has_list_comm(&list.log),
        "{label}: no COMM of the list receive consumes over [D; m]"
    );
    let comms = data_comms(list, &data);
    let [first, second] = comms.as_slice() else {
        panic!("{label}: the list receive fires in two COMMs over [D]: {comms:?}");
    };
    assert_eq!(
        first.consume.channel_hashes, second.consume.channel_hashes,
        "{label}: the bind and the retire consume over the data channel of the collection"
    );
    match (first.produces.as_slice(), second.produces.as_slice()) {
        ([taken], [other]) => assert_ne!(
            taken, other,
            "{label}: the bind and the retire take two different records"
        ),
        _ => panic!("{label}: each COMM of the list receive takes one record: {comms:?}"),
    }
}

/// Added by decision 101 (C5.4): checks that each list of the LM-b chain `lmb` fires through an
/// offer. The chain plays [`LMB_RECORDS`], [`LMB_WAITERS`] and [`LMB_REMOVALS`]. The waiters
/// deploy parks two consumes, one over the data channel `[D]` of each collection. The removals
/// hold exactly one COMM of each parked consume, and that COMM takes one record (rule CR-13). A
/// receive of the removals has a consume of its own, so the COMM of a parked consume shows that
/// the parked waiter fired: CE-1 through the send of `x2`, and CE-2 through LIST-CASCADE.
fn assert_offer_fires(label: &str, lmb: &[Played]) {
    let data = data_hashes(lmb);
    let [_, parked, removals] = lmb else {
        panic!("{label}: the LM-b chain plays three deploys");
    };
    let waiters: Vec<&Consume> = parked
        .log
        .iter()
        .filter_map(|event| match event {
            Event::IoEvent(IOEvent::Consume(consume)) => match consume.channel_hashes.as_slice() {
                [channel] if data.contains(channel) => Some(consume),
                _ => None,
            },
            Event::IoEvent(IOEvent::Produce(_)) | Event::Comm(_) => None,
        })
        .collect();
    assert_eq!(
        waiters.len(),
        2,
        "{label}: the LM-b waiters park two consumes over [D]: {waiters:?}"
    );
    for waiter in waiters {
        let fires: Vec<&COMM> = removals
            .log
            .iter()
            .filter_map(|event| match event {
                Event::Comm(comm) if comm.consume == *waiter => Some(comm),
                Event::Comm(_) | Event::IoEvent(_) => None,
            })
            .collect();
        match fires.as_slice() {
            [fire] => assert_eq!(
                fire.produces.len(),
                1,
                "{label}: the COMM of the parked waiter {waiter:?} takes one record: {fire:?}"
            ),
            _ => panic!(
                "{label}: exactly one COMM of the removals consumes the parked waiter {waiter:?}: \
                 {fires:?}"
            ),
        }
    }
}

/// The stash of the list chain of `space_native_vectordb_replay_equal`.
const LIST_STASH: &str = "rrs-native-list";

/// The records of the list chain as one deploy: three vectors on `a`.
const LIST_RECORDS: &str = "a!([1.0, 0.0]) | a!([0.8, 0.6]) | a!([0.0, 1.0])";

// Changed by decision 101 (C5.4): a list receive binds one record over `[D]` and retires the
// other member with `K_retire` (rule CR-13), so no COMM consumes over `[D; 2]`.
/// The list of two of the list chain as one deploy. It runs after the records of its collection,
/// so it fires at once in two COMMs over `[D]`: the bind takes the first member, which carries
/// the list, and `K_retire` takes the other member (decision 101, rule CR-13).
const LIST_RECEIVE: &str =
    r#"for (@list <- a ~ ([1.0, 0.0]; k=2, scores=true)) { out!(["list", list]) }"#;

/// Plays the deploys `terms` in order on a new chain at [`AMPLE_LIMIT`], and certifies each play
/// through its own rigged replay. Each deploy has the random state of its label. It returns the
/// plays in order.
async fn play_chain(label: &str, terms: &[String]) -> Vec<Played> {
    let mut chain = Chain::new().await;
    let mut plays = Vec::with_capacity(terms.len());
    for (position, term) in terms.iter().enumerate() {
        let label = format!("{label}, deploy {position}");
        let played = chain.play(term, &label, AMPLE_LIMIT).await;
        assert!(
            played.result.errors.is_empty(),
            "{label}: {:?}",
            played.result.errors
        );
        let certification = certify(&played, term, AMPLE_LIMIT).await;
        assert_reproduces(&label, &played, &certification);
        plays.push(played);
    }
    plays
}

// Changed by decision 101 (C5.4): a list receive binds one record over `[D]` and retires the
// other members with `K_retire` (rule CR-13), so no COMM consumes over `[D; m]`. The check that
// no COMM of LM-b consumes over `[D; m]` became vacuous, so the test now finds the COMM of each
// parked waiter.
/// P6 step 5 and decisions 93 and 101: every query shape of both VectorDB families plays, and
/// rigged replay reproduces the play. Two chains fix the orders
/// that the claims on the shape of a fire need. In the list chain, a list receive of two runs
/// after its records and fires at once in exactly two COMMs over the data channel `[D]`, each
/// with one record: the bind carries the list, and `K_retire` takes the other member (rule
/// CR-13). No COMM consumes over `[D; m]` ([`assert_list_fire`]). In the LM-b chain, the waiters
/// park before the removals, so the two lists fire through an offer: CE-1 through the send of
/// `x2`, and CE-2 through LIST-CASCADE. Each waiter parks one consume over `[D]`, and exactly one
/// COMM of the removals consumes it, with one record ([`assert_offer_fires`]).
#[test]
fn space_native_vectordb_replay_equal() {
    for workers in RACING_WORKERS {
        racing_runtime(workers).block_on(async {
            for urn in VECTORDB_FAMILIES {
                let label = format!("{urn}, {workers} workers");
                let single = space_program(urn, VECTORDB_CTOR, VECTORDB_SINGLE);
                check_play(&format!("{label}, single"), &single, VECTORDB_SINGLE_LABELS).await;
                let groups = space_program(urn, VECTORDB_CTOR, VECTORDB_GROUPS);
                check_play(&format!("{label}, groups"), &groups, &VECTORDB_GROUP_LABELS).await;
                let lists = play_chain(&format!("{label}, list chain"), &[
                    stashing(urn, VECTORDB_CTOR, LIST_STASH, LIST_RECORDS),
                    with_stash(LIST_STASH, LIST_RECEIVE),
                ])
                .await;
                let list = lists.last().expect("the list chain plays its receive");
                assert!(
                    delivers(list, "list"),
                    "{label}: the list chain delivers the list: {:?}",
                    list.outputs
                );
                // Changed by decision 101 (C5.4): rule CR-13 removed the COMM over `[D; m]`. The
                // list receive now fires in one bind and one `K_retire`, each over `[D]`.
                assert_list_fire(&label, &lists);
                let paths = space_program(urn, VECTORDB_CTOR, VECTORDB_LIST_PATHS);
                check_play(&format!("{label}, LM-b"), &paths, &VECTORDB_LIST_LABELS).await;
                let lmb = play_chain(&format!("{label}, LM-b chain"), &[
                    stashing(urn, VECTORDB_CTOR, LMB_STASH, LMB_RECORDS),
                    with_stash(LMB_STASH, LMB_WAITERS),
                    with_stash(LMB_STASH, LMB_REMOVALS),
                ])
                .await;
                let [_, parked, removals] = lmb.as_slice() else {
                    panic!("{label}: the LM-b chain plays three deploys");
                };
                assert_parks(&format!("{label}, the LM-b waiters"), parked);
                for wanted in VECTORDB_LIST_LABELS {
                    assert!(
                        delivers(removals, wanted),
                        "{label}: the LM-b removals deliver {wanted}: {:?}",
                        removals.outputs
                    );
                }
                // Changed by decision 101 (C5.4): no COMM consumes over `[D; m]` since rule
                // CR-13, so this check passes for any fire. The new check finds the COMM of each
                // parked waiter in the removals.
                assert_offer_fires(&label, &lmb);
            }
        });
    }
}

/// P6 step 5 and decision 93: LIST-CASCADE past the round cap (decision 49), as a chain of three
/// deploys. The first deploy stores `img` and the documents, the
/// second parks the list waiters, and the third removes `img`. One transaction fires at most
/// `FIRE_ROUND_CAP` rounds, so the transaction of the receive delivers at most that many
/// outputs. Every document delivers, so the settle job of the receive carries the other fires.
/// On each runtime of `RACING_WORKERS`, where 0 is the current-thread runtime, each deploy
/// certifies through its own rigged replay.
#[test]
fn space_native_vectordb_cascade_carries_at_the_cap() {
    let records = stashing(
        "rho:space:hashmap:vectordb",
        CAP_CTOR,
        CAP_STASH,
        &cap_records(),
    );
    let waiters = with_stash(CAP_STASH, &cap_waiters());
    let removal = with_stash(CAP_STASH, CAP_REMOVAL);
    let carried = CAP_WAITERS - (FIRE_ROUND_CAP - 1);
    for workers in RACING_WORKERS {
        racing_runtime(workers).block_on(async {
            let label = format!("the cap chain, {workers} workers");
            let mut chain = Chain::new().await;
            let stored = chain
                .play(&records, "rrs-native-cap-records", AMPLE_LIMIT)
                .await;
            assert!(
                stored.result.errors.is_empty(),
                "{label}: the records: {:?}",
                stored.result.errors
            );
            let certification = certify(&stored, &records, AMPLE_LIMIT).await;
            assert_reproduces(&format!("{label}, the records"), &stored, &certification);
            let parked = chain
                .play(&waiters, "rrs-native-cap-waiters", AMPLE_LIMIT)
                .await;
            assert_parks(&format!("{label}, the waiters"), &parked);
            let certification = certify(&parked, &waiters, AMPLE_LIMIT).await;
            assert_reproduces(&format!("{label}, the waiters"), &parked, &certification);
            let played = chain
                .play(&removal, "rrs-native-cap-removal", AMPLE_LIMIT)
                .await;
            assert!(
                played.result.errors.is_empty(),
                "{label}: the removal runs to its end: {:?}",
                played.result.errors
            );
            // The receive makes `FIRE_ROUND_CAP` fire rounds: its own fire, then one cascade fire
            // after each lift. The settle job lifts and fires the other waiters.
            //
            // Changed by rule R0 of the replay design: the settle job stages its anchor first, one
            // COMM on the config channel. The receive declares its own first operation, so it
            // stages no anchor.
            assert_eq!(
                config_comms(&played),
                1,
                "{label}: the settle job stages one anchor"
            );
            assert_eq!(
                space_comms(&played),
                2 * FIRE_ROUND_CAP - 1 + 2 * carried + 1,
                "{label}: the receive fires {FIRE_ROUND_CAP} rounds, and its settle job carries \
                 {carried} fires after its anchor"
            );
            assert_eq!(
                played.outputs.len(),
                CAP_WAITERS + 1,
                "{label}: one output for each document and one for img: {:?}",
                played.outputs
            );
            let certification = certify(&played, &removal, AMPLE_LIMIT).await;
            assert_reproduces(&label, &played, &certification);
        });
    }
}

/// A semantic failure of a VectorDB operation aborts the deploy with its code in play,
/// and rigged replay reproduces the failure: a send to a full collection (`CapacityExceeded`)
/// and a vector of the wrong length (`DimensionMismatch`).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn space_native_vectordb_errors_reproduce() {
    for (label, ctor, body, code) in [
        (
            "capacity",
            r#""default"; capacity=2, dimensions=2"#,
            "a!([1.0, 0.0]) | a!([0.0, 1.0]) | a!([1.0, 1.0])",
            "CapacityExceeded",
        ),
        (
            "dimensions",
            VECTORDB_CTOR,
            "a!([1.0, 2.0, 3.0])",
            "DimensionMismatch",
        ),
    ] {
        let term = space_program("rho:space:hashmap:vectordb", ctor, body);
        let played = fresh_play(&term, AMPLE_LIMIT).await;
        let errors = format!("{:?}", played.result.errors);
        assert!(errors.contains(code), "{label}: {errors}");
        let certification = certify(&played, &term, AMPLE_LIMIT).await;
        assert_reproduces(label, &played, &certification);
    }
}

/// The stash of the LM-b chain of `space_native_vectordb_replay_equal`.
const LMB_STASH: &str = "rrs-native-lmb";

/// The records of LM-b as one deploy: `x1` on `a`, and `img` and two documents on `b`.
const LMB_RECORDS: &str = r#"a!([1.0, 0.0]) |
b!("img"; embedding=[10.0, 1.0]) | b!("doc"; embedding=[10.0, 2.0]) | b!("doc"; embedding=[10.0, 3.0])"#;

/// The list waiters of LM-b as one deploy. The waiter of CE-1 refuses the list `[x1]`, and the
/// waiter of CE-2 refuses `[img, doc]`, so both park.
const LMB_WAITERS: &str = r#"for (@[p, q] <- a ~ ([1.0, 0.0]; k=2)) { out!(["pair", p, q]) } |
for (@["doc", "doc"] <- b ~ ([1.0, 0.0]; k=2)) { out!(["docs", 2]) }"#;

/// The removals of LM-b as one deploy. The send of `x2` fires the waiter of CE-1 with the
/// incoming datum. The receive of `img` removes it, so LIST-CASCADE fires the waiter of CE-2
/// with `[doc, doc]`.
const LMB_REMOVALS: &str =
    r#"a!([1.0, 0.5]) | for (@"img" <- b ~ ([1.0, 0.0])) { out!(["img", 1]) }"#;

// ─── Allocations (P9 step 2) ───────────────────────────────────────────────────────────────────

/// P9 step 2. On an Array and a Vector space, two deploys with one `new` in a `use` block each,
/// and one deploy with two nested `new`s, play and certify. Each `new` takes the allocator record
/// of the space and stores the next one, so after each deploy the allocator channel holds one
/// record.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn space_native_nested_allocations_replay() {
    for (store, urn, ctor) in [
        ("array", "rho:space:array:queue", r#""default"; size=8"#),
        ("vector", "rho:space:vector:queue", r#""default""#),
    ] {
        let mut chain = support::certify::Chain::new().await;
        let setup = format!(
            r#"new factory(`{urn}`) in {{ for (space <- factory!?({ctor})) {{ @"rrs-p9-allocations"!(*space) }} }}"#
        );
        let deploys = [
            setup.as_str(),
            r#"for (space <<- @"rrs-p9-allocations") { use space { new n in { Nil } } }"#,
            r#"for (space <<- @"rrs-p9-allocations") { use space { new n in { Nil } } }"#,
            r#"for (space <<- @"rrs-p9-allocations") { use space { new n in { new m in { Nil } } } }"#,
        ];
        let mut space = None;
        for (step, term) in deploys.into_iter().enumerate() {
            let label = format!("rrs-p9-allocations-{store}-{step}");
            let played = chain.play(term, &label, AMPLE_LIMIT).await;
            assert!(
                played.result.errors.is_empty(),
                "{label}: play fails: {:?}",
                played.result.errors
            );
            let certification = certify(&played, term, AMPLE_LIMIT).await;
            assert_reproduces(&label, &played, &certification);
            if space.is_none() {
                let stash = chain.values("rrs-p9-allocations").await;
                assert_eq!(stash.len(), 1, "{label}: one datum holds the handle");
                space = Some(support::session::native(&stash[0][0]));
            }
            let native = space.expect("the setup stores the handle");
            let records = chain.data(&allocator::allocator_channel(native)).await;
            assert_eq!(records.len(), 1, "{label}: one allocator record");
        }
    }
}

// ─── Racing replay (decisions 92 and 93) ───────────────────────────────────────────────────────

/// The runs of each racing family on each runtime (decision 93).
const RACING_RUNS: usize = 3;

// Changed by decision 111: the racing runtimes also hold the current-thread runtime, as the base
// runs its racing tests (`random_candidate_order.rs`, P-1 and P-6 of DR-132).
/// The worker threads of the racing runtimes, where 0 is the current-thread runtime (decision
/// 111). Each run replays its own record, and no test needs the current-thread runtime to pass.
const RACING_WORKERS: [usize; 3] = [0, 2, 8];

/// The body of a cell race. One of the two sends on `a` fails at the occupied cell, so its job
/// commits an anchor only. The send and the receive on `b` race with it.
const CELL_RACE: &str = r#"a!(1) | a!(2) | b!(5) | for (@y <- b) { out!(["take", y]) }"#;

/// The body of a persistent send that three receives take.
const PERSISTENT_SEND: &str = r#"a!!(1) | for (@x <- a) { out!(["o1", x]) } |
for (@y <- a) { out!(["o2", y]) } | for (@z <- a) { out!(["o3", z]) }"#;

/// The body of a race on one collection: `pairs` sends on `a`, and one receive on `a` for each
/// send.
fn collection_race(pairs: usize) -> String {
    (1..=pairs)
        .map(|value| format!(r#"a!({value}) | for (@x <- a) {{ out!(["take", x]) }}"#))
        .collect::<Vec<_>>()
        .join(" |\n")
}

/// The families of the racing properties, each with a label and a deploy. Each family races the
/// space transactions of one space or of two spaces. The families hold a positional failure,
/// many stores and fires on one collection, joins, peeks, and persistent sends and receives. A
/// family holds at most one failure, because the aggregate of two failures keeps the order in
/// which their tasks end.
///
/// Added by decision 124 (L1, plan-join-batch Step 7 item 4): the families also hold a set
/// cascade, whose guarded joins park in the racing orders where their random picks take class 0
/// and then fire in the cascade of a later removal, and a VectorDB cascade: the cap program of
/// `space_native_vectordb_cascade_carries_at_the_cap` as one deploy. Its list waiters park
/// before the removal of `img` only in some racing orders, so LIST-CASCADE runs in some runs
/// only. One deploy rarely parks enough waiters to reach the round cap, which the chain of that
/// test reaches.
fn racing_families() -> Vec<(&'static str, String)> {
    let default = "\"default\"";
    vec![
        (
            "a cell race with a positional failure",
            space_program("rho:space:hashmap:cell", default, CELL_RACE),
        ),
        (
            "sixteen sends and sixteen receives on one queue",
            space_program("rho:space:hashmap:queue", default, &collection_race(16)),
        ),
        (
            "two joins race their produces on a bag",
            space_program(
                "rho:space:hashmap:bag",
                default,
                r#"for (@x <- a & @y <- b) { out!(["join", x, y]) } |
for (@x <- a & @y <- b) { out!(["join", x, y]) } | a!(1) | b!(2) | a!(3) | b!(4)"#,
            ),
        ),
        (
            "two peeks and a take on a stack",
            space_program(
                "rho:space:hashmap:stack",
                default,
                r#"a!(1) | a!(2) | for (@x <<- a) { out!(["peek", x]) } |
for (@y <<- a) { out!(["peek", y]) } | for (@z <- a) { out!(["take", z]) }"#,
            ),
        ),
        (
            "a persistent send and three receives on a bag",
            space_program("rho:space:hashmap:bag", default, PERSISTENT_SEND),
        ),
        (
            "a persistent send and three receives on a set",
            space_program("rho:space:hashmap:set", default, PERSISTENT_SEND),
        ),
        (
            "a persistent receive on a priority queue",
            space_program(
                "rho:space:hashmap:priorityqueue",
                default,
                r#"a!(1; priority=1) | a!(2; priority=0) | a!(3) |
for (@x <= a) { out!(["each", x]) }"#,
            ),
        ),
        (
            "two receives race for the prefix of a PathMap",
            space_program(
                "rho:space:pathmap:bag",
                default,
                r#"use space { @[*a, 1]!(5) | @[*a, 2]!(6) } |
for (@v <- a) { out!(["prefix", v]) } | for (@w <- a) { out!(["prefix", w]) }"#,
            ),
        ),
        (
            "a cell race and a queue race in two spaces",
            format!(
                "{} |\n{}",
                space_program("rho:space:hashmap:cell", default, CELL_RACE),
                space_program("rho:space:hashmap:queue", default, &collection_race(4)),
            ),
        ),
        // Added by decision 124 (L1, plan-join-batch Step 7 item 4): a set cascade. A guarded
        // join parks when its random pick takes class 0, and the cascade of a later removal fires
        // it on the DR-75 tuple once that tuple passes its guard: after the removal of class 0
        // when class 0 comes first in DR-75. This happens in the racing orders where the joins
        // park before the removals.
        (
            "two guarded joins and the removal of class 0 on a set",
            space_program("rho:space:hashmap:set", default, SET_CASCADE_RACE),
        ),
        // Added by decision 124 (L1, plan-join-batch Step 7 item 4): the VectorDB cascade of the
        // cap program, whose records, list waiters and removal of `img` race. LIST-CASCADE runs
        // in the racing orders where list waiters park before the removal.
        (
            "the VectorDB cascade of the cap program",
            space_program(
                "rho:space:hashmap:vectordb",
                CAP_CTOR,
                &format!("{} |\n{} |\n{CAP_REMOVAL}", cap_records(), cap_waiters()),
            ),
        ),
    ]
}

/// Added by decision 124 (L1, plan-join-batch Step 7 item 4): the body of the set cascade family
/// of [`racing_families`]: two members of class 0, the values 1 and 2 on `a` and the values 7
/// and 8 on `b`, two joins that admit `x != 0`, and the receive of class 0, which retires the
/// class.
const SET_CASCADE_RACE: &str = r#"a!(0) | a!(0) | a!(1) | a!(2) | b!(7) | b!(8) |
for (@x <- a & @y <- b where x != 0) { out!(["join", 1, x, y]) } |
for (@x <- a & @y <- b where x != 0) { out!(["join", 2, x, y]) } |
for (@0 <- a) { out!(["zero", 0]) }"#;

/// Plays each racing family `RACING_RUNS` times on a runtime with each worker count of
/// `RACING_WORKERS`, and certifies each play through its own rigged replay. A run that breaks
/// `invariant` adds the reason of `check` to the failures, and the property holds when no run
/// fails. Non-vacuity: some family shows two or more log orders (DR-132), and some run fails at
/// an occupied cell.
fn check_racing(invariant: &str, check: fn(&Played, &Certification) -> Result<(), String>) {
    let families = racing_families();
    let mut orders: BTreeMap<&str, BTreeSet<Vec<String>>> = BTreeMap::new();
    let mut anchored = 0_usize;
    let mut failures = Vec::new();
    for workers in RACING_WORKERS {
        let runtime = racing_runtime(workers);
        for (family, term) in &families {
            for run in 0..RACING_RUNS {
                let label = format!("{family}, {workers} workers, run {run}");
                let (played, certification) = runtime.block_on(async {
                    let played = fresh_play(term, AMPLE_LIMIT).await;
                    let certification = certify(&played, term, AMPLE_LIMIT).await;
                    (played, certification)
                });
                orders.entry(*family).or_default().insert(
                    played
                        .log
                        .iter()
                        .map(|event| format!("{event:?}"))
                        .collect(),
                );
                if format!("{:?}", played.result.errors).contains("CellOccupied") {
                    anchored += 1;
                }
                if let Err(reason) = check(&played, &certification) {
                    failures.push(format!("{label}: {reason}"));
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{invariant}: {} failures: {failures:#?}",
        failures.len()
    );
    assert!(
        anchored > 0,
        "{invariant}: no run fails at an occupied cell"
    );
    assert!(
        orders.values().any(|seen| seen.len() >= 2),
        "{invariant}: no family shows two log orders: {:?}",
        orders
            .iter()
            .map(|(family, seen)| (family, seen.len()))
            .collect::<Vec<_>>()
    );
}

/// Agreement: rigged replay ends with the verdict of play and reaches the state of play. The
/// error codes, the cost and the post-state root of replay are those of play, and replay uses
/// each COMM event of the log of play ([`verdict`]).
fn agreement(played: &Played, certification: &Certification) -> Result<(), String> {
    verdict(&played.result, Some(&played.root), certification)
}

/// ExactRows: rigged replay uses each COMM event of the log of play.
fn exact_rows(_: &Played, certification: &Certification) -> Result<(), String> {
    certification
        .complete
        .clone()
        .map_err(|error| format!("replay leaves COMM events of the log unused: {error}"))
}

/// Decisions 92 and 156, Agreement of `RiggedSpaceReplayOrder.tla`: each racing replay ends
/// with the verdict of its play and reaches the post-state of its play. A positional failure
/// repeats through its anchor.
#[test]
fn space_racing_replay_agrees_with_play() { check_racing("Agreement", agreement) }

/// Decisions 92 and 156, ExactRows of `RiggedSpaceReplayOrder.tla`: each racing replay uses
/// each COMM event of the log of its play.
#[test]
fn space_racing_replay_completes_every_row() { check_racing("ExactRows", exact_rows) }
