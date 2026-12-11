//! The P5 tests of the reducer hooks (P5 design v3 A.8 and A.10, batch HOOKS).
//!
//! * A receive with a query routes the inner channel of the query. The agent of the space
//!   checks the query, the default space fails with `QuerySpecUnsupported`, and the inner channel
//!   takes the read rule of HEAD.
//! * The named params of a send to a collection reach the agent of the space, and positional
//!   params still abort at the hook.
//! * A `new` in a `use` block, a `new` with space annotations, and the handle method `gensym` run
//!   one allocation job for each space of their names (F11). The job reads the config of the
//!   space, so a missing space fails at `new` (decision 46).
//! * Replay reproduces play for all of these deploys.
//!
//! The deploys run on the family `hashmap:queue`, the only family that the family agent wires
//! when this suite is written. Its store has no allocator, so each allocation job answers
//! `Baseline`: the job reads the config and commits nothing, and the names keep the random
//! draws of HEAD. The unit tests of `reified/reducer_hooks.rs` and `reified/handle.rs` drive the
//! index names of a store with an allocator.

#[path = "support/mod.rs"]
mod support;

use models::rhoapi::Par;
use models::rust::utils::{new_gint_par, new_gstring_par};
use proptest::prelude::{prop_assert, prop_assert_eq, prop_oneof, Just, Strategy};
use proptest::test_runner::TestCaseError;
use rholang::rust::interpreter::errors::InterpreterError;
use rholang::rust::interpreter::reified::route::{classify_channel, ChannelClass};
use rholang::rust::interpreter::spaces::namespace::{
    self, Durability, NameTail, NativeSpace, ReifiedId, SID_LEN,
};
use support::certify::{assert_reproduces, certify, logged_space_channels, Chain, AMPLE_LIMIT};
use support::props::{check, runtime_config, tokio_runtime};
use support::session::{
    comms_on, config_channel, counter_channel, events_touching, injected, native, with_space,
    Injections, Session, Space,
};
use tokio::sync::Mutex;

/// The factory of every space of this suite.
const QUEUE: &str = "rho:space:hashmap:queue";

/// The constructor of every space of this suite, as Rholang source.
const DEFAULT: &str = r#""default""#;

/// The code of ca-canary for a receive on a bundle without the read flag (`unbundle_receive`):
/// the text of its error. Changed by the base change to ca-canary (cost mapping C1.6): ca-canary
/// reports this case with a `ReduceError`.
const NOT_READABLE: &str = "Trying to read from non-readable channel.";

fn gint(value: i64) -> Par { new_gint_par(value, Vec::new(), false) }

fn gstring(value: &str) -> Par { new_gstring_par(value.to_string(), Vec::new(), false) }

/// A space that no factory created.
fn missing_space() -> NativeSpace {
    NativeSpace {
        sid: [0x5A; SID_LEN],
        durability: Durability::Durable,
    }
}

/// The bare handle of `space`.
fn handle_of(space: NativeSpace) -> Par { namespace::gprivate(namespace::handle_channel(space)) }

/// The allocator channel `A(sid)` of `space`.
fn allocator_of(space: NativeSpace) -> Par {
    namespace::gprivate(namespace::allocator_channel(space))
}

/// The injected names of the suite: the handle and a name of a space that no factory created.
fn missing_injections() -> Injections {
    let space = missing_space();
    Injections::from([
        (injected("missing-handle"), handle_of(space)),
        (
            injected("missing-name"),
            namespace::gprivate(namespace::name_id(space, NameTail::Random([0x11; 32]))),
        ),
    ])
}

/// A session with one queue space and its two names `a` and `b`.
async fn queue_session() -> (Session, Space) {
    let mut session = Session::new().await;
    let space = session.setup(QUEUE, DEFAULT).await;
    (session, space)
}

/// The 32-byte tail of a name of `space` with a random tail.
fn random_tail(name: &Par, space: NativeSpace) -> [u8; 32] {
    match namespace::reified_id_of(name) {
        Some(ReifiedId::Name(found, NameTail::Random(tail))) if found == space => tail,
        other => panic!("the name is not a random-tail name of the space: {other:?}"),
    }
}

/// The elements of a `Par` that holds exactly one list.
fn list_elements(par: &Par) -> Vec<Par> {
    match par.exprs.as_slice() {
        [models::rhoapi::Expr {
            expr_instance: Some(models::rhoapi::expr::ExprInstance::EListBody(list)),
        }] => list.ps.clone(),
        other => panic!("the value is not one list: {other:?}"),
    }
}

// ── QUERY ────────────────────────────────────────────────────────────────────────────────────

/// A query on a collection of a queue space reaches the agent of the space, which rejects it
/// with `QuerySpecUnsupported` before the bump, so the record stays and the counter does not
/// move. A forged channel in a `use` block and a readable bundle around a space name route to
/// the space too. A query on a name of a missing space fails in the agent with `DanglingName`,
/// which shows that the hook routes the inner channel instead of rejecting the tuple.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hooks_query_routes_the_inner_channel() {
    let (mut session, space) = queue_session().await;
    session
        .run(&with_space("a!(1)"), "rrs-p5-hooks-query-seed")
        .await;
    let counter = session.counter(space.space, &space.a).await;
    let injections = missing_injections();
    for (label, body, code) in [
        (
            "value",
            r#"for (@x <- a ~ 1) { @"rrs-query"!(x) }"#,
            "QuerySpecUnsupported",
        ),
        (
            "named",
            r#"for (@x <- a ~ (; k=1)) { @"rrs-query"!(x) }"#,
            "QuerySpecUnsupported",
        ),
        (
            "read-only-bundle",
            r#"for (@x <- @{bundle-{*a}} ~ 1) { @"rrs-query"!(x) }"#,
            "QuerySpecUnsupported",
        ),
        (
            "forged-in-use",
            r#"use space { for (@x <- @"docs" ~ (1; k=2)) { Nil } }"#,
            "QuerySpecUnsupported",
        ),
        (
            "missing-space",
            r#"new n(`rho:rrs:test:missing-name`) in { for (@x <- n ~ 1) { Nil } }"#,
            "DanglingName",
        ),
    ] {
        session
            .fail_with(
                &with_space(body),
                &format!("rrs-p5-hooks-query-{label}"),
                &injections,
                &[code],
            )
            .await;
    }
    assert!(session.values("rrs-query").await.is_empty());
    assert_eq!(
        session.records(space.space, &space.a).await,
        vec![(0, vec![gint(1)], false)],
        "a rejected query takes no record"
    );
    assert_eq!(
        session.counter(space.space, &space.a).await,
        counter,
        "and bumps no counter"
    );
    assert!(session
        .data(&counter_channel(space.space, &gstring("docs")))
        .await
        .is_empty());
}

/// A query on the default space fails with `QuerySpecUnsupported`, also in a join, and the
/// QUERY tuple never becomes a channel of the host: the receive does not park.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hooks_query_on_the_default_space_fails_closed() {
    let mut session = Session::new().await;
    for (label, body) in [
        ("host", r#"for (@x <- @"rrs-p5-host" ~ 1) { Nil }"#),
        (
            "unforgeable",
            r#"new p in { for (@x <- p ~ (1; k=2)) { Nil } }"#,
        ),
        (
            "join",
            r#"for (@x <- @"rrs-p5-left" ~ 1 & @y <- @"rrs-p5-right") { Nil }"#,
        ),
    ] {
        session
            .fail_with(
                body,
                &format!("rrs-p5-hooks-default-{label}"),
                &Injections::new(),
                &["QuerySpecUnsupported"],
            )
            .await;
    }
    // The same receive without a query parks on the host, as in HEAD.
    session
        .run(
            r#"for (@x <- @"rrs-p5-host") { @"rrs-p5-got"!(x) } | @"rrs-p5-host"!(5)"#,
            "rrs-p5-hooks-default-control",
        )
        .await;
    assert_eq!(session.values("rrs-p5-got").await, vec![vec![gint(5)]]);
}

/// The inner channel of a query takes the read rule of `unbundle_receive`, with the text of
/// HEAD: a bundle without the read flag fails, and a bundle with it gives its body.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hooks_query_inner_channel_takes_the_read_rule() {
    let mut session = Session::new().await;
    for (label, body) in [
        (
            "write-only",
            r#"new w in { for (@x <- @{bundle+{*w}} ~ 1) { Nil } }"#,
        ),
        (
            "no-flags",
            r#"new w in { for (@x <- @{bundle0{*w}} ~ 1) { Nil } }"#,
        ),
        ("head", r#"new w in { for (@x <- @{bundle+{*w}}) { Nil } }"#),
    ] {
        session
            .fail_with(
                body,
                &format!("rrs-p5-hooks-read-{label}"),
                &Injections::new(),
                &[NOT_READABLE],
            )
            .await;
    }
    session
        .fail_with(
            r#"new w in { for (@x <- @{bundle-{*w}} ~ 1) { Nil } }"#,
            "rrs-p5-hooks-read-readable",
            &Injections::new(),
            &["QuerySpecUnsupported"],
        )
        .await;
}

// ── Params ───────────────────────────────────────────────────────────────────────────────────

/// The named params of a send to a collection reach the agent (P5b). The queue takes no send
/// param, so its agent fails with `UnknownParam` before the bump. A name of a missing space fails
/// in the agent with `DanglingName`, which the hook of P4 reported as `UnknownParam`. Positional
/// params still abort at the hook, before the agent.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hooks_named_params_reach_the_agent() {
    let (mut session, space) = queue_session().await;
    let injections = missing_injections();
    for (label, body, code) in [
        ("named", "a!(1; k=1)", "UnknownParam"),
        ("persistent", "a!!(1; priority=0)", "UnknownParam"),
        ("forged", r#"use space { @"x"!(1; k=1) }"#, "UnknownParam"),
        ("positional", "a!(1; 2)", "PositionalParamsUnsupported"),
        ("missing-named", "n!(1; k=1)", "DanglingName"),
        (
            "missing-positional",
            "n!(1; 2)",
            "PositionalParamsUnsupported",
        ),
    ] {
        let body = format!("new n(`{}`) in {{ {body} }}", injected("missing-name"));
        let deploy = session
            .fail_with(
                &with_space(&body),
                &format!("rrs-p5-hooks-params-{label}"),
                &injections,
                &[code],
            )
            .await;
        if code == "UnknownParam" {
            assert!(
                format!("{:?}", deploy.result.errors).contains("is not a param of this channel"),
                "{label}"
            );
        }
    }
    assert!(session.records(space.space, &space.a).await.is_empty());
    assert!(session
        .data(&counter_channel(space.space, &space.a))
        .await
        .is_empty());
}

// ── Allocation jobs (F11) ────────────────────────────────────────────────────────────────────

/// A `new` in a `use` block runs one allocation job for the space of the block. The job of a
/// HashMap space reads the config and commits nothing, so the deploy makes no event on `A(sid)`,
/// and the name keeps the draw of HEAD as its tail. A missing space fails at `new` with
/// `DanglingHandle`. A `use` block without `new`, and a `new` without plain binders, run no job.
///
/// Changed by rule R0 of the replay design: the send `n!(1)` stages its anchor first. So the
/// only events of the deploy on `C(sid)` are the consume of the config record and its COMM.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hooks_new_in_use_runs_one_allocation_job() {
    let (mut session, space) = queue_session().await;
    let deploy = session
        .run(
            &with_space(
                r#"new out in { use space { new n in { out!(*n) | n!(1) } } | for (@n <- out) { @"rrs-use-new"!(n) } }"#,
            ),
            "rrs-p5-hooks-use-new",
        )
        .await;
    // Changed by rule R0 of the replay design: the anchor of the send `n!(1)`.
    assert_eq!(
        events_touching(&deploy.log, &config_channel(space.space)),
        2
    );
    assert_eq!(comms_on(&deploy.log, &config_channel(space.space)), 1);
    assert_eq!(events_touching(&deploy.log, &allocator_of(space.space)), 0);
    let minted = session.sole("rrs-use-new").await;
    assert_eq!(session.records(space.space, &minted).await, vec![(
        0,
        vec![gint(1)],
        false
    )]);
    session
        .run(
            &with_space(
                r#"new out in { new n in { out!(*n) } | for (@n <- out) { @"rrs-plain-new"!(n) } }"#,
            ),
            "rrs-p5-hooks-use-new",
        )
        .await;
    let plain = session.sole("rrs-plain-new").await;
    assert_eq!(
        namespace::sole_gprivate_id(&plain),
        Some(&random_tail(&minted, space.space)[..]),
        "the job keeps the draw of HEAD"
    );

    let injections = missing_injections();
    session
        .fail_with(
            r#"new h(`rho:rrs:test:missing-handle`) in { use h { new n in { Nil } } }"#,
            "rrs-p5-hooks-use-new-missing",
            &injections,
            &["DanglingHandle"],
        )
        .await;
    for (label, source) in [
        (
            "no-new",
            r#"new h(`rho:rrs:test:missing-handle`) in { use h { Nil } }"#,
        ),
        (
            "uris-only",
            r#"new h(`rho:rrs:test:missing-handle`) in { use h { new stdout(`rho:io:stdout`) in { Nil } } }"#,
        ),
    ] {
        let deploy = session
            .deploy_with(
                source,
                &format!("rrs-p5-hooks-use-new-{label}"),
                &injections,
            )
            .await;
        assert!(
            deploy.result.errors.is_empty(),
            "{label}: {:?}",
            deploy.result.errors
        );
    }
}

/// A `new` with space annotations runs one allocation job for each distinct space of its plain
/// binders, the space of the use-context included. Each name keeps the draw of HEAD, a binder
/// without a space keeps its name, and the jobs commit nothing on HashMap spaces. A missing
/// annotated space fails at `new` with `DanglingHandle`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hooks_newspace_runs_one_job_per_distinct_space() {
    let (mut session, space) = queue_session().await;
    session
        .run(
            r#"new factory(`rho:space:hashmap:queue`) in { for (other <- factory!?("default")) { @"rrs-other"!(*other) } }"#,
            "rrs-p5-hooks-other",
        )
        .await;
    let other = native(&session.sole("rrs-other").await);
    let mut injections = missing_injections();
    injections.insert(injected("other"), handle_of(other));
    let annotated = format!(
        r#"new o(`{}`), out in {{ new x : space, y, z : o, w : space in {{ out!([*x, *y, *z, *w]) }} | for (@names <- out) {{ @"rrs-annotated"!(names) }} }}"#,
        injected("other")
    );
    let deploy = session
        .deploy_with(
            &with_space(&annotated),
            "rrs-p5-hooks-newspace",
            &injections,
        )
        .await;
    assert!(
        deploy.result.errors.is_empty(),
        "{:?}",
        deploy.result.errors
    );
    for checked in [space.space, other] {
        assert_eq!(events_touching(&deploy.log, &config_channel(checked)), 0);
        assert_eq!(events_touching(&deploy.log, &allocator_of(checked)), 0);
    }
    let plain = format!(
        r#"new o(`{}`), out in {{ new x, y, z, w in {{ out!([*x, *y, *z, *w]) }} | for (@names <- out) {{ @"rrs-plain"!(names) }} }}"#,
        injected("other")
    );
    let deploy = session
        .deploy_with(&with_space(&plain), "rrs-p5-hooks-newspace", &injections)
        .await;
    assert!(
        deploy.result.errors.is_empty(),
        "{:?}",
        deploy.result.errors
    );
    let names = list_elements(&session.sole("rrs-annotated").await);
    let draws = list_elements(&session.sole("rrs-plain").await);
    assert_eq!(names.len(), 4);
    for (index, owner) in [
        (0, Some(space.space)),
        (1, None),
        (2, Some(other)),
        (3, Some(space.space)),
    ] {
        match owner {
            Some(owner) => {
                assert_eq!(
                    classify_channel(&names[index]),
                    ChannelClass::SpaceName(owner)
                );
                assert_eq!(
                    namespace::sole_gprivate_id(&draws[index]),
                    Some(&random_tail(&names[index], owner)[..]),
                    "binder {index} keeps the draw of HEAD"
                );
            }
            None => assert_eq!(names[index], draws[index], "binder {index} keeps its name"),
        }
    }
    let deploy = session
        .deploy_with(
            &with_space(&format!(
                r#"new o(`{}`), out in {{ use o {{ new u : space, v in {{ out!([*u, *v]) }} }} | for (@names <- out) {{ @"rrs-in-use"!(names) }} }}"#,
                injected("other")
            )),
            "rrs-p5-hooks-newspace-use",
            &injections,
        )
        .await;
    assert!(
        deploy.result.errors.is_empty(),
        "{:?}",
        deploy.result.errors
    );
    let in_use = list_elements(&session.sole("rrs-in-use").await);
    assert_eq!(
        classify_channel(&in_use[0]),
        ChannelClass::SpaceName(space.space)
    );
    assert_eq!(classify_channel(&in_use[1]), ChannelClass::SpaceName(other));
    session
        .fail_with(
            &with_space(
                r#"new m(`rho:rrs:test:missing-handle`) in { new x : space, y : m in { Nil } }"#,
            ),
            "rrs-p5-hooks-newspace-missing",
            &injections,
            &["DanglingHandle"],
        )
        .await;
}

/// The handle method `gensym` runs one allocation job first. On a HashMap space the job answers
/// `Baseline`, so the reply is the random-tail name of P4, and the call makes no event on
/// `C(sid)` or `A(sid)`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hooks_gensym_runs_an_allocation_job() {
    let (mut session, space) = queue_session().await;
    let deploy = session
        .run(
            &with_space(r#"for (n <- space!?("gensym")) { @"rrs-gensym"!(*n) }"#),
            "rrs-p5-hooks-gensym",
        )
        .await;
    let name = session.sole("rrs-gensym").await;
    random_tail(&name, space.space);
    assert_eq!(
        events_touching(&deploy.log, &config_channel(space.space)),
        0
    );
    assert_eq!(events_touching(&deploy.log, &allocator_of(space.space)), 0);
    assert!(session.data(&allocator_of(space.space)).await.is_empty());
}

// ── Replay ───────────────────────────────────────────────────────────────────────────────────

/// One deploy of the replay test: its label, its source and its expected error codes.
struct Program {
    label: &'static str,
    source: String,
    codes: Vec<&'static str>,
}

/// Replay reproduces play for the deploys of the hooks: a `new` in a `use` block, a `new` with
/// annotations, `gensym`, a rejected query and rejected params. Rigged replay certifies each
/// deploy: it gives the codes, the cost and the root of play, and it uses each COMM event of the
/// log.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hooks_replay_equal() {
    let (mut session, _space) = queue_session().await;
    let injections = missing_injections();
    let programs = [
        Program {
            label: "rrs-p5-hooks-replay-use-new",
            source: with_space(
                r#"use space { new n in { n!(1) | for (@v <- n) { @"rrs-replay-v"!(v) } } }"#,
            ),
            codes: Vec::new(),
        },
        Program {
            label: "rrs-p5-hooks-replay-newspace",
            source: with_space(r#"new x : space, y in { x!(2) | y!(3) }"#),
            codes: Vec::new(),
        },
        Program {
            label: "rrs-p5-hooks-replay-gensym",
            source: with_space(r#"for (n <- space!?("gensym")) { @"rrs-replay-g"!(*n) }"#),
            codes: Vec::new(),
        },
        Program {
            label: "rrs-p5-hooks-replay-query",
            source: with_space(r#"for (@x <- a ~ 1) { Nil }"#),
            codes: vec!["QuerySpecUnsupported"],
        },
        Program {
            label: "rrs-p5-hooks-replay-params",
            source: with_space("a!(1; k=1)"),
            codes: vec!["UnknownParam"],
        },
        Program {
            label: "rrs-p5-hooks-replay-missing",
            source: r#"new h(`rho:rrs:test:missing-handle`) in { use h { new n in { Nil } } }"#
                .to_string(),
            codes: vec!["DanglingHandle"],
        },
    ];
    for program in &programs {
        let deploy = session
            .deploy_with(&program.source, program.label, &injections)
            .await;
        assert_eq!(
            deploy.codes(),
            program.codes,
            "{}: the play codes",
            program.label
        );
    }
}

// ── Play and rigged replay (decision 46) ─────────────────────────────────────────────────────

/// A deploy whose only space work is the allocation job of `new` in a `use` block.
const NEW_IN_USE: &str =
    r#"new h(`rho:rrs:test:missing-handle`) in { use h { new n in { Nil } } }"#;

/// The control: the same `use` block without `new` does no space work.
const USE_ONLY: &str = r#"new h(`rho:rrs:test:missing-handle`) in { use h { Nil } }"#;

/// Decision 47: play runs the allocation job of `new` in a `use` block. The handle names a
/// missing space, so the job fails with `DanglingHandle` after the read of the config and before
/// any staged operation. Since P7 (DG-3), the error names the space id of the handle. Rigged
/// replay reproduces the failure: the same error codes, the cost of play, and each COMM event of
/// the log used. The same `use` block without `new` makes no space entry, so it plays without an
/// error.
#[tokio::test]
async fn hooks_new_in_use_play_and_replay_agree() {
    let mut chain = Chain::new().await;
    let played = chain
        .play_with(
            NEW_IN_USE,
            "rrs-p5-hooks-new-in-use",
            AMPLE_LIMIT,
            missing_injections(),
        )
        .await;
    assert_eq!(played.result.errors, vec![InterpreterError::ReduceError(
        format!(
            "reified:DanglingHandle: the space {} of this handle does not exist",
            "5a".repeat(32)
        )
    )]);
    assert!(
        logged_space_channels(&played).is_empty()
            && played.durable.is_empty()
            && played.residue.is_empty(),
        "play logs and stores nothing on a channel of a space"
    );
    let certification = certify(&played, NEW_IN_USE, AMPLE_LIMIT).await;
    assert_reproduces("new in use", &played, &certification);

    let control = chain
        .play_with(
            USE_ONLY,
            "rrs-p5-hooks-use-only",
            AMPLE_LIMIT,
            missing_injections(),
        )
        .await;
    assert!(
        control.result.errors.is_empty(),
        "{:?}",
        control.result.errors
    );
    assert!(
        logged_space_channels(&control).is_empty() && control.durable.is_empty(),
        "the control makes no space entry"
    );
}

// ── Property ─────────────────────────────────────────────────────────────────────────────────

/// The inner channel of a generated query: a host channel, a fresh unforgeable name, the space
/// name `a` of the queue space, a name of a missing space, or a forged channel in a `use` block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Inner {
    Host,
    Unforgeable,
    SpaceName,
    MissingSpace,
    ForgedInUse,
}

/// A bundle around the inner channel: none, read-only (`bundle-`), write-only (`bundle+`) or
/// without flags (`bundle0`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wrapper {
    Bare,
    ReadOnly,
    WriteOnly,
    NoFlags,
}

/// One case: the inner channel, its bundle, the payload, and an optional named param `k`.
#[derive(Clone, Debug)]
struct QueryCase {
    inner: Inner,
    wrapper: Wrapper,
    payload: Vec<i64>,
    named: Option<i64>,
}

fn arb_query_case() -> impl Strategy<Value = QueryCase> {
    (
        prop_oneof![
            Just(Inner::Host),
            Just(Inner::Unforgeable),
            Just(Inner::SpaceName),
            Just(Inner::MissingSpace),
            Just(Inner::ForgedInUse),
        ],
        prop_oneof![
            Just(Wrapper::Bare),
            Just(Wrapper::ReadOnly),
            Just(Wrapper::WriteOnly),
            Just(Wrapper::NoFlags),
        ],
        proptest::collection::vec(0_i64..100, 0..3),
        proptest::option::of(1_i64..10),
    )
        .prop_map(|(inner, wrapper, mut payload, named)| {
            if payload.is_empty() && named.is_none() {
                payload.push(0);
            }
            QueryCase {
                inner,
                wrapper,
                payload,
                named,
            }
        })
}

impl QueryCase {
    /// The receive of the case as a deploy body of `with_space`.
    fn body(&self) -> String {
        let channel = match self.inner {
            Inner::Host => r#"@"rrs-p5-prop-host""#.to_string(),
            Inner::Unforgeable => "p".to_string(),
            Inner::SpaceName => "a".to_string(),
            Inner::MissingSpace => "n".to_string(),
            Inner::ForgedInUse => r#"@"rrs-p5-prop-docs""#.to_string(),
        };
        let channel = match (self.wrapper, self.inner) {
            (Wrapper::Bare, _) => channel,
            (wrapper, Inner::Host | Inner::ForgedInUse) => {
                let process = channel.trim_start_matches('@').to_string();
                format!("@{{{}{{{process}}}}}", bundle_keyword(wrapper))
            }
            (wrapper, Inner::Unforgeable | Inner::SpaceName | Inner::MissingSpace) => {
                format!("@{{{}{{*{channel}}}}}", bundle_keyword(wrapper))
            }
        };
        let payload = self
            .payload
            .iter()
            .map(i64::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        let query = match self.named {
            Some(value) => format!("({payload}; k={value})"),
            None => format!("({payload};)"),
        };
        let receive = format!("for (@x <- {channel} ~ {query}) {{ @\"rrs-p5-prop-got\"!(x) }}");
        let receive = match self.inner {
            Inner::ForgedInUse => format!("use space {{ {receive} }}"),
            Inner::Host | Inner::Unforgeable | Inner::SpaceName | Inner::MissingSpace => receive,
        };
        format!(
            "new p, n(`{}`) in {{ {receive} }}",
            injected("missing-name")
        )
    }

    /// The model of `query_source_routes_inner_channel` (`SpaceRefs.v`): a bundle without the
    /// read flag fails with the text of HEAD. Otherwise the inner channel routes: the default
    /// space fails with `QuerySpecUnsupported`, the queue space rejects the query in its agent
    /// with the same code, and a missing space fails in its agent with `DanglingName`.
    fn expected(&self) -> &'static str {
        match (self.wrapper, self.inner) {
            (Wrapper::WriteOnly | Wrapper::NoFlags, _) => NOT_READABLE,
            (Wrapper::Bare | Wrapper::ReadOnly, Inner::MissingSpace) => "DanglingName",
            (
                Wrapper::Bare | Wrapper::ReadOnly,
                Inner::Host | Inner::Unforgeable | Inner::SpaceName | Inner::ForgedInUse,
            ) => "QuerySpecUnsupported",
        }
    }
}

fn bundle_keyword(wrapper: Wrapper) -> &'static str {
    match wrapper {
        Wrapper::Bare => "",
        Wrapper::ReadOnly => "bundle-",
        Wrapper::WriteOnly => "bundle+",
        Wrapper::NoFlags => "bundle0",
    }
}

/// Property of `query_source_routes_inner_channel` (`SpaceRefs.v`, P5b), end to end through
/// Rholang: a receive with a query routes the inner channel of the query, under the read rule of
/// HEAD. Each deploy fails with the code of the model, leaves no space data, takes no record of
/// the queue and bumps no counter, so the receive never becomes a waiter.
#[test]
fn prop_query_source_routes_inner_channel() {
    let runtime = tokio_runtime();
    let (session, space) = runtime.block_on(async {
        let (mut session, space) = queue_session().await;
        session.run(&with_space("a!(1)"), "rrs-p5-prop-seed").await;
        (session, space)
    });
    let session = Mutex::new(session);
    let counter =
        runtime.block_on(async { session.lock().await.counter(space.space, &space.a).await });
    let injections = missing_injections();
    check(runtime_config(), arb_query_case(), |case| {
        runtime.block_on(async {
            let mut session = session.lock().await;
            let label = format!("rrs-p5-prop-{case:?}");
            let deploy = session
                .deploy_with(&with_space(&case.body()), &label, &injections)
                .await;
            prop_assert_eq!(
                deploy.codes(),
                vec![case.expected().to_string()],
                "{:?}",
                case
            );
            prop_assert!(deploy.residue.is_empty(), "{:?} left space data", case);
            prop_assert_eq!(session.records(space.space, &space.a).await, vec![(
                0,
                vec![gint(1)],
                false
            )]);
            prop_assert_eq!(session.counter(space.space, &space.a).await, counter);
            prop_assert!(session.values("rrs-p5-prop-got").await.is_empty());
            Ok::<(), TestCaseError>(())
        })
    });
}
