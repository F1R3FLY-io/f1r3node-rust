//! The `temp` qualifier, the volatile sweep and the dangling ids of P7 (design v3, W1 and W2).
//!
//! Every deploy plays and certifies through rigged replay,
//! as a validator replays a deploy (`support::certify`). After each play,
//! the hot store holds no record of a volatile channel (the residue check of VR-2).
//!
//! Changed by the base change to ca-canary (owner ruling B10): the sweep is the data-only sweep
//! of ca-canary. It keeps the waiting continuations and the join entries of volatile channels.
//!
//! | Test | Property |
//! |---|---|
//! | `space_temp_replay_equal_{hashmap,pathmap,array,vector}` | Each of the 24 families plays its program with the `temp` qualifier without error, delivers every part, leaves no volatile record, and rigged replay reproduces the play (error codes, cost, post-state root, and a use of each COMM event of the log). |
//! | `space_temp_swept_at_deploy_end` | The program of each family with `default` leaves durable space channels with records or waiters before the checkpoint, and with `temp` leaves no space record and writes no durable space channel. |
//! | `space_temp_join_stays_parked` | A parked join of a `temp` space and its join entries stay in the post-state, as the merger of ca-canary needs. The sweep removes the record of the join. |
//! | `space_temp_failed_deploy_reverts` | A `temp` deploy that aborts (`CellOccupied`) is swept on the `Err` path, and rigged replay reproduces the failure. |
//! | `space_temp_many_volatile_keys_export` | A deploy with forty volatile collections certifies, and the sweep removes the records of all forty collections (VR-10). |
//! | `reified_ephemeral_dangling_next_deploy` | A handle and a name of a `temp` space that an earlier deploy stored fail in a later deploy at every entry point of DG-1: a send and a receive on the name (`DanglingName`), a handle call, `use` and `new x : h` (`DanglingHandle`), `getSpaceAgent` (typed reply with the space id), and a parked continuation that fires into the dead space. Each error names the space id, and rigged replay reproduces each deploy. |
//! | `reified_ephemeral_dangling_charge_is_fixed` | The failing deploy costs the same phlo whatever the dead space held (DG-4). |
//! | `reified_ephemeral_cost_charged` | On each racing runtime, a `temp` program and the same program with `default` each certify, pay phlo and deliver an allowed label set. So `temp` operations pay as durable operations do (QT-3, decisions 93 and 111). |
//! | `reified_sweep_runs_at_each_casper_entry_point` | Play, rigged replay and the exploratory deploy sweep. The unit test `reified_sweep_runs_at_each_entry_point_of_the_reducer` of the reducer hooks covers `inj` directly. |
//! | `reducer_qualifier_matrix` | The factories accept `default`, `temp` and `seq` on every family with a schema but HashSet. A HashSet factory takes only `seq` and refuses `default` and `temp` with `BadConstructorArgument` (HS-6). Rigged replay keeps the job order of play (rule R2 of the replay design), so no factory refuses `seq`. A `temp` or `seq` space takes no `mirror` (`InvalidParam`). |
//! | `reified_handle_qualifier_method_temp_seq` | The handle method `qualifier` of a `temp` space replies `"temp"`, and of a `seq` space `"seq"`. |
//! | `reified_fips_example_temp_pathmap` | The example code of the FIPS with a `temp` PathMap space: names of both spaces in one `new`, a forged name in `use`, a same-space join and a sequential receive, `getSpaceAgent` and `assertEqual`. The handles name the same spaces inside and outside the `new` block, the deploy certifies, and the sweep removes the records of the `temp` space. |
//! | `prop_sweep_complete` | For generated `temp` programs of every family with extra stores and waiters, the hot store holds no volatile record after the deploy, on the `Ok` and the `Err` path, and rigged replay reproduces the play. |

#[path = "support/mod.rs"]
mod support;

use models::rhoapi::expr::ExprInstance;
use models::rhoapi::{Expr, Par};
use models::rust::reified::builders;
use models::rust::reified::encoding::encode_params;
use models::rust::reified::params::SendParam;
use models::rust::space_factory_urn::{SpaceFactoryUrn, SpaceInner, SpaceOuter, SpaceQualifier};
use models::rust::utils::{new_elist_par, new_gbool_par, new_gint_par, new_gstring_par};
use proptest::prelude::{Just, Strategy};
use proptest::strategy::Union;
use proptest::test_runner::TestCaseError;
use rholang::rust::interpreter::errors::InterpreterError;
use rholang::rust::interpreter::spaces::errors::SpaceError;
use rholang::rust::interpreter::spaces::factory::constructor::FactoryConstructor;
use rholang::rust::interpreter::spaces::factory::defaults::constructor_schema;
use rholang::rust::interpreter::spaces::families::Family;
use rholang::rust::interpreter::spaces::namespace::{self, Durability, ReifiedId, SpaceId};
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::hashing::stable_hash_provider::hash_from_hashes;
use rspace_plus_plus::rspace::trace::event::{Event, IOEvent};
use support::certify::{assert_reproduces, certify, fresh_play, Chain, Played, AMPLE_LIMIT, OUT};
use support::family_programs::{space_program, KindProfile, Profiles};
use support::kind_kit::{
    check_cost_charged, check_play_replay, check_qualifier_matrix, check_sweep, delivers,
    play_and_certify,
};
use support::props::{check, racing_runtime, runtime_config, tokio_runtime, RACING_WORKERS};

// ─── Helpers ───────────────────────────────────────────────────────────────────────────────────

/// The codes of `errors`: the `<Code>` of each `reified:<Code>:` error, the Debug form of every
/// other error. An aggregate error gives the codes of its parts.
fn error_codes(errors: &[InterpreterError]) -> Vec<String> {
    let mut codes = Vec::with_capacity(errors.len());
    for error in errors {
        push_codes(error, &mut codes);
    }
    codes
}

fn push_codes(error: &InterpreterError, codes: &mut Vec<String>) {
    match error {
        InterpreterError::AggregateError { interpreter_errors } => {
            for inner in interpreter_errors {
                push_codes(inner, codes);
            }
        }
        InterpreterError::ReduceError(message) => codes.push(
            message
                .strip_prefix("reified:")
                .and_then(|rest| rest.split(':').next())
                .map(str::to_owned)
                .unwrap_or_else(|| message.clone()),
        ),
        other => codes.push(format!("{other:?}")),
    }
}

/// The messages of the `ReduceError`s of `errors`.
fn messages(errors: &[InterpreterError]) -> Vec<String> {
    let mut messages = Vec::new();
    for error in errors {
        match error {
            InterpreterError::AggregateError { interpreter_errors } => {
                messages.extend(self::messages(interpreter_errors));
            }
            InterpreterError::ReduceError(message) => messages.push(message.clone()),
            _ => {}
        }
    }
    messages
}

/// Plays `term` on `chain`, checks the residue, and certifies it.
async fn chain_play(chain: &mut Chain, term: &str, label: &str) -> Played {
    let played = chain.play(term, label, AMPLE_LIMIT).await;
    assert!(
        played.residue.is_empty(),
        "{label}: the sweep leaves no volatile record: {:?}",
        played.residue
    );
    let certification = certify(&played, term, AMPLE_LIMIT).await;
    assert_reproduces(label, &played, &certification);
    played
}

// ─── 24 families with `temp` ───────────────────────────────────────────────────────────────────

/// Changed by decision 146: plays the program of each plain family of the store row `store`
/// with `temp` and certifies the play. The kind kit holds the check
/// (`kind_kit::check_play_replay`).
async fn check_temp_outer(store: &str) {
    for profile in Profiles::built_in().plain_on(store) {
        check_play_replay(&profile, SpaceQualifier::Temp).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn space_temp_replay_equal_hashmap() { check_temp_outer("hashmap").await }

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn space_temp_replay_equal_pathmap() { check_temp_outer("pathmap").await }

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn space_temp_replay_equal_array() { check_temp_outer("array").await }

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn space_temp_replay_equal_vector() { check_temp_outer("vector").await }

/// The program of each family leaves records or waiters behind. With `default` they stay on
/// durable space channels. With `temp` the sweep removes the records, and no durable space
/// channel holds state. Changed by decision 146: the kind kit holds the check
/// (`kind_kit::check_sweep`). Changed by the base change to ca-canary (owner ruling B10): the
/// waiters of a `temp` space stay.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn space_temp_swept_at_deploy_end() {
    for profile in Profiles::built_in().plain() {
        check_sweep(&profile).await;
    }
}

/// A join of a `temp` space that never fires stays parked until the end of the deploy, with its
/// join entries.
///
/// Changed by the base change to ca-canary (owner ruling B10): the data-only sweep removes the
/// record on `a` and keeps the parked join and its join entries. So the post-state holds the
/// join record of the logged consume, as the merger of ca-canary needs
/// (`merger/state_change.rs`).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn space_temp_join_stays_parked() {
    let term = space_program(
        "rho:space:hashmap:bag",
        r#""temp""#,
        r#"for (@p <- a & @q <- b) { out!(["join", p, q]) } | a!(1) | out!(["parked", 0])"#,
    );
    let played = play_and_certify("temp join", &term).await;
    assert!(
        played.result.errors.is_empty(),
        "{:?}",
        played.result.errors
    );
    assert!(delivers(&played, "parked"));
    assert!(!delivers(&played, "join"), "the join waits for b");
    let volatile_data = |channel: &Blake2b256Hash| {
        matches!(
            played.channels.get(channel).and_then(namespace::reified_id_of),
            Some(ReifiedId::Data(space, _)) if space.durability == Durability::Ephemeral
        )
    };
    let join = played
        .log
        .iter()
        .find_map(|event| match event {
            Event::IoEvent(IOEvent::Consume(consume))
                if consume.channel_hashes.len() == 2
                    && consume.channel_hashes.iter().all(&volatile_data) =>
            {
                Some(consume)
            }
            _ => None,
        })
        .expect("the log holds the consume of the join");
    let reader = played
        .history
        .get_history_reader(&played.root)
        .expect("read the post-state");
    let waiting = reader
        .get_continuations_proj_binary(&hash_from_hashes(&join.channel_hashes))
        .expect("read the parked join");
    assert_eq!(waiting.len(), 1, "the parked join stays");
    for channel in &join.channel_hashes {
        let entries = reader
            .get_joins_proj_binary(channel)
            .expect("read the join entries");
        assert!(!entries.is_empty(), "the join entry stays");
        let records = reader
            .get_data_proj_binary(channel)
            .expect("read the records");
        assert!(records.is_empty(), "the sweep removes the records");
    }
}

/// A `temp` cell that receives two records aborts with `CellOccupied`. The sweep runs on the
/// `Err` path, and rigged replay reproduces the failure.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn space_temp_failed_deploy_reverts() {
    let term = space_program(
        "rho:space:hashmap:cell",
        r#""temp""#,
        r#"for (@x <- b) { out!(["late", x]) } | a!(1) | a!(2)"#,
    );
    let played = play_and_certify("temp cell occupied", &term).await;
    assert_eq!(error_codes(&played.result.errors), vec!["CellOccupied"]);
}

/// Forty collections of one `temp` space in one deploy: the sweep removes the records of all
/// forty collections (VR-10), and the play certifies.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn space_temp_many_volatile_keys_export() {
    let names: Vec<String> = (0..40).map(|i| format!("f{i}")).collect();
    let sends: Vec<String> = names
        .iter()
        .enumerate()
        .map(|(i, name)| format!("{name}!({i})"))
        .collect();
    let body = format!(
        "use space {{ new {} in {{ {} }} }} | out!([\"stored\", 40])",
        names.join(", "),
        sends.join(" | ")
    );
    let term = space_program("rho:space:hashmap:bag", r#""temp""#, &body);
    let played = play_and_certify("many volatile keys", &term).await;
    assert!(
        played.result.errors.is_empty(),
        "{:?}",
        played.result.errors
    );
    assert!(delivers(&played, "stored"));
}

// ─── Dangling ids ──────────────────────────────────────────────────────────────────────────────

const STASH: &str = "rrs-p7-stash";
const WAKE: &str = "rrs-p7-wake";
const REPLY: &str = "rrs-p7-reply";

/// A deploy that creates a `temp` queue, stores its handle and a name on the public channel
/// [`STASH`], parks a durable continuation on [`WAKE`] that sends on the name, and stores
/// `records` records on the name.
fn creation(records: usize) -> String {
    let sends: Vec<String> = (0..records).map(|i| format!("x!({i})")).collect();
    format!(
        r#"new factory(`rho:space:hashmap:queue`) in {{
  for (space <- factory!?("temp")) {{
    for (x <- space!?("gensym")) {{
      @"{STASH}"!(*space, *x) | for (_ <- @"{WAKE}") {{ x!(99) }} | {}
    }}
  }}
}}"#,
        sends.join(" | ")
    )
}

/// The space id of the `temp` space whose name the chain stored on [`STASH`].
async fn stashed_space(chain: &Chain) -> SpaceId {
    let stashed = chain.values(STASH).await;
    let [entry] = stashed.as_slice() else {
        panic!("one stash entry: {stashed:?}");
    };
    let name = entry.get(1).expect("the stash holds the name");
    match namespace::reified_id_of(name) {
        Some(ReifiedId::Name(space, _)) => {
            assert_eq!(space.durability, Durability::Ephemeral);
            space.sid
        }
        other => panic!("the stashed name is a space name: {other:?}"),
    }
}

/// Plays `term` on `chain` and checks that it fails with the one code `code` and names `sid`.
async fn expect_dangling(chain: &mut Chain, term: &str, label: &str, code: &str, sid: SpaceId) {
    let played = chain_play(chain, term, label).await;
    assert_eq!(
        error_codes(&played.result.errors),
        vec![code.to_string()],
        "{label}"
    );
    let hex = hex::encode(sid);
    assert!(
        messages(&played.result.errors)
            .iter()
            .any(|message| message.contains(&hex)),
        "{label}: the error names the space id {hex}: {:?}",
        played.result.errors
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reified_ephemeral_dangling_next_deploy() {
    let mut chain = Chain::new().await;
    let created = chain_play(&mut chain, &creation(2), "create").await;
    assert!(
        created.result.errors.is_empty(),
        "{:?}",
        created.result.errors
    );
    let sid = stashed_space(&chain).await;
    let peek = format!(r#"for (handle, name <<- @"{STASH}")"#);
    for (label, body, code) in [
        ("send on the name", "{ name!(2) }", "DanglingName"),
        (
            "receive on the name",
            "{ for (@v <- name) { Nil } }",
            "DanglingName",
        ),
        (
            "handle call",
            r#"{ for (_ <- handle!?("config")) { Nil } }"#,
            "DanglingHandle",
        ),
        ("use", "{ use handle { Nil } }", "DanglingHandle"),
        (
            "new in the space",
            "{ new y : handle in { Nil } }",
            "DanglingHandle",
        ),
    ] {
        expect_dangling(&mut chain, &format!("{peek} {body}"), label, code, sid).await;
    }
    expect_dangling(
        &mut chain,
        &format!(r#"@"{WAKE}"!(Nil)"#),
        "parked continuation fires into the dead space",
        "DanglingName",
        sid,
    )
    .await;
    let agent = format!(
        r#"new gsa(`rho:space:getSpaceAgent`) in {{
  {peek} {{ for (@reply <- gsa!?(*handle)) {{ @"{REPLY}"!(reply) }} }}
}}"#
    );
    let played = chain_play(&mut chain, &agent, "getSpaceAgent").await;
    assert!(
        played.result.errors.is_empty(),
        "{:?}",
        played.result.errors
    );
    let replies = chain.values(REPLY).await;
    let [reply] = replies.as_slice() else {
        panic!("one reply: {replies:?}");
    };
    let debug = format!("{reply:?}");
    assert!(
        debug.contains("rho:space:error") && debug.contains("DanglingHandle"),
        "{debug}"
    );
    let detail = sid.iter().map(|byte| byte.to_string()).collect::<Vec<_>>();
    assert!(
        debug.contains("spaceId") && debug.contains(&format!("[{}]", detail.join(", "))),
        "the reply names the space id: {debug}"
    );
}

/// The phlo of the failing deploy of a dead name, for a dead space that held `records` records.
async fn dangling_usage(records: usize) -> u64 {
    let mut chain = Chain::new().await;
    chain_play(&mut chain, &creation(records), "create").await;
    let played = chain_play(
        &mut chain,
        &format!(r#"for (handle, name <<- @"{STASH}") {{ name!(2) }}"#),
        "dangling",
    )
    .await;
    assert_eq!(error_codes(&played.result.errors), vec!["DanglingName"]);
    u64::try_from(played.result.cost.value).expect("a cost is not negative")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reified_ephemeral_dangling_charge_is_fixed() {
    assert_eq!(dangling_usage(1).await, dangling_usage(20).await);
}

// ─── Charges ───────────────────────────────────────────────────────────────────────────────────

#[test]
fn reified_ephemeral_cost_charged() {
    for workers in RACING_WORKERS {
        racing_runtime(workers).block_on(ephemeral_cost_run(workers));
    }
}

/// Added by decision 93 (decision 111): one run of [`reified_ephemeral_cost_charged`]. The
/// `temp` program and its `default` twin each certify, pay phlo and deliver an allowed label
/// set. Changed by decision 146: the kind kit holds the check (`kind_kit::check_cost_charged`),
/// and this run names the two qualifiers.
async fn ephemeral_cost_run(workers: usize) {
    let profiles = Profiles::built_in();
    for profile in [
        profiles.family("hashmap", "bag"),
        profiles.family("pathmap", "queue"),
    ] {
        let label = format!("{} on {workers} workers", profile.label());
        check_cost_charged(&profile, &label, &[
            SpaceQualifier::Default,
            SpaceQualifier::Temp,
        ])
        .await;
    }
}

// ─── Entry points ──────────────────────────────────────────────────────────────────────────────

/// Play and rigged replay sweep (`play_and_certify` checks the residue of play and the
/// post-state root of replay), and the exploratory entry sweeps too.
///
/// The exploratory entry of Casper evaluates on a runtime that it spawns at the state of a block
/// and then drops (`play_exploratory_deploy`), so the test checks the residue of that runtime
/// after the evaluation.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reified_sweep_runs_at_each_casper_entry_point() {
    let term = Profiles::built_in()
        .family("hashmap", "queue")
        .program(SpaceQualifier::Temp);
    play_and_certify("play and replay", &term).await;
    let mut chain = Chain::new().await;
    let explored = chain
        .explore(&term)
        .await
        .expect("the exploratory deploy succeeds");
    assert!(
        explored.residue.is_empty(),
        "the exploratory deploy sweeps: {:?}",
        explored.residue
    );
}

// ─── Qualifiers ────────────────────────────────────────────────────────────────────────────────

/// The constructor list `[qualifier, PARAMS?]` of `family` with its required params and `extra`.
fn constructor(family: SpaceFactoryUrn, qualifier: &str, extra: Vec<SendParam>) -> Par {
    let mut params = extra;
    match (family.outer, family.inner) {
        (SpaceOuter::Array, _) => params.push(SendParam::Named(
            "size".to_string(),
            new_gint_par(8, Vec::new(), false),
        )),
        (_, SpaceInner::VectorDb) => {
            params.push(SendParam::Named(
                "capacity".to_string(),
                new_gint_par(4, Vec::new(), false),
            ));
            params.push(SendParam::Named(
                "dimensions".to_string(),
                new_gint_par(2, Vec::new(), false),
            ));
        }
        _ => {}
    }
    let mut ctor = vec![new_gstring_par(qualifier.to_string(), Vec::new(), false)];
    if let Some(params) = builders::send_params(params).expect("valid params") {
        if let Some(tuple) = encode_params(&params).expect("valid params") {
            ctor.push(tuple);
        }
    }
    new_elist_par(ctor, Vec::new(), false, None, Vec::new(), false)
}

#[test]
fn reducer_qualifier_matrix() {
    let profiles = Profiles::built_in();
    for family in SpaceFactoryUrn::all() {
        let Some(_) = constructor_schema(family) else {
            assert!(
                matches!(
                    FactoryConstructor::validate(family, &constructor(family, "temp", Vec::new())),
                    Err(SpaceError::FamilyUnavailable { .. })
                ),
                "{family}: a family without a schema has no factory"
            );
            continue;
        };
        // Changed by decision 146: the kind kit holds the matrix of the qualifiers. It reads the
        // qualifiers of the family from the registry (`kind_kit::check_qualifier_matrix`). This
        // test pins what the registry gives: a HashSet family takes `seq` only (HS-6), and each
        // other family takes each qualifier.
        let profile = Family::of_urn(family)
            .and_then(|registered| profiles.of(registered))
            .unwrap_or_else(|| panic!("{family}: a family with a schema has a profile"));
        let expected: &[SpaceQualifier] = match family.outer {
            SpaceOuter::HashSet => &[SpaceQualifier::Seq],
            _ => &SpaceQualifier::ALL,
        };
        let taken: Vec<SpaceQualifier> = SpaceQualifier::ALL
            .into_iter()
            .filter(|qualifier| profile.family.supports_qualifier(*qualifier))
            .collect();
        assert_eq!(taken, expected, "{family}: the qualifiers of the family");
        check_qualifier_matrix(&profile);
        if matches!(family.inner, SpaceInner::VectorDb) {
            let mirror = || {
                vec![SendParam::Named(
                    "mirror".to_string(),
                    new_gstring_par("chroma".to_string(), Vec::new(), false),
                )]
            };
            assert!(
                FactoryConstructor::validate(family, &constructor(family, "default", mirror()))
                    .is_ok(),
                "{family}: a default space takes a mirror"
            );
            for qualifier in ["temp", "seq"] {
                assert_eq!(
                    FactoryConstructor::validate(family, &constructor(family, qualifier, mirror())),
                    Err(SpaceError::InvalidParam {
                        key: "mirror".to_string()
                    }),
                    "{family}: a {qualifier} space takes no mirror"
                );
            }
        }
    }
}

/// The handle method `qualifier` of a `temp` space replies `"temp"`, and of a `seq` space
/// `"seq"` (P7 steps 1 and 2).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reified_handle_qualifier_method_temp_seq() {
    for qualifier in ["temp", "seq"] {
        let term = format!(
            r#"new factory(`rho:space:hashmap:bag`) in {{
  for (space <- factory!?("{qualifier}")) {{
    for (@qualifier <- space!?("qualifier")) {{ @"{OUT}"!(qualifier) }}
  }}
}}"#
        );
        let played = play_and_certify(&format!("qualifier method {qualifier}"), &term).await;
        assert!(
            played.result.errors.is_empty(),
            "{:?}",
            played.result.errors
        );
        assert_eq!(played.out, vec![vec![new_gstring_par(
            qualifier.to_string(),
            Vec::new(),
            false
        )]]);
    }
}

// ─── The FIPS example ──────────────────────────────────────────────────────────────────────────

/// The elements after the label of each output list of `played` whose first element is the
/// string `label`.
fn labelled(played: &Played, label: &str) -> Vec<Vec<Par>> {
    let label = new_gstring_par(label.to_string(), Vec::new(), false);
    played
        .out
        .iter()
        .filter_map(|pars| match pars.as_slice() {
            [value] => match value.exprs.as_slice() {
                [Expr {
                    expr_instance: Some(ExprInstance::EListBody(list)),
                }] => Some(list.ps.clone()),
                _ => None,
            },
            _ => None,
        })
        .filter_map(|elements| match elements.split_first() {
            Some((first, rest)) if *first == label => Some(rest.to_vec()),
            _ => None,
        })
        .collect()
}

/// The example code of the FIPS (Reifying RSpaces) with a `temp` PathMap space and without
/// theories. Names of both spaces come from one `new` in `use space_1`. A forged name goes to
/// `space_1`, and a same-space join of the `temp` space precedes a sequential receive. The
/// agents of both spaces equal their FIPS aliases, and the handles name the same spaces inside
/// and outside the `new` block. The deploy certifies, and the sweep removes the `temp` space.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reified_fips_example_temp_pathmap() {
    let term = format!(
        r#"new HMB(`rho:space:HashMapBagSpace`), PM(`rho:space:PathMapSpace`),
    getSpaceAgent(`rho:space:getSpaceAgent`), assertEqual(`rho:assert:assertEqual`), out in {{
  for (space_1 <- HMB!?("default"); space_2 <- PM!?("temp")) {{
    use space_1 {{
      new x_1 : space_2, x_2 : space_2, x_3, x_4 in {{
        x_1!(1) | x_2!(2) | x_3!(3) | x_4!(4) |
        @{{*x_3 | *x_4}}!(5) |
        for (@y_1 <- x_1 & @y_2 <- x_2; @y_3 <- x_3) {{ out!(["join", y_1, y_2, y_3]) }} |
        for (@f <- @{{*x_3 | *x_4}}) {{ out!(["forged", f]) }} |
        for (@agent_1 <- getSpaceAgent!?(*space_1); @agent_2 <- getSpaceAgent!?(*space_2)) {{
          for (@hmb <- assertEqual!?(agent_1, *HMB); @pm <- assertEqual!?(agent_2, *PM)) {{
            out!(["agents", hmb, pm])
          }}
        }} |
        out!(["inside", *space_1, *space_2])
      }} |
      out!(["outside", *space_1, *space_2])
    }}
  }} |
  for (@value <= out) {{ @"{OUT}"!(value) }}
}}"#
    );
    let played = play_and_certify("FIPS example", &term).await;
    assert!(
        played.result.errors.is_empty(),
        "{:?}",
        played.result.errors
    );
    let int = |value: i64| new_gint_par(value, Vec::new(), false);
    let yes = new_gbool_par(true, Vec::new(), false);
    assert_eq!(labelled(&played, "join"), vec![vec![
        int(1),
        int(2),
        int(3)
    ]]);
    assert_eq!(labelled(&played, "forged"), vec![vec![int(5)]]);
    assert_eq!(labelled(&played, "agents"), vec![vec![yes.clone(), yes]]);
    let inside = labelled(&played, "inside");
    assert_eq!(inside.len(), 1, "{:?}", played.outputs);
    assert_eq!(
        inside,
        labelled(&played, "outside"),
        "the handles name the same spaces inside and outside the new block"
    );
    assert!(
        !played.durable.is_empty(),
        "the default space keeps the record of x_4"
    );
}

// ─── Property ──────────────────────────────────────────────────────────────────────────────────

/// One generated `temp` program: a family, extra records on `e` and extra waiters on `e` whose
/// pattern matches nothing.
#[derive(Clone, Copy, Debug)]
struct SweepCase {
    profile: KindProfile,
    records: usize,
    waiters: usize,
}

impl SweepCase {
    /// The family program of `KindProfile::program` with the extra records and waiters beside
    /// its parts, inside the scope of the names `a` to `e`.
    fn term(self) -> String {
        let records = (0..self.records).map(|i| format!("e!({})", 1_000 + i));
        let waiters = (0..self.waiters).map(|_| r#"for (@"never" <- e) { Nil }"#.to_string());
        let mut parts: Vec<String> = self
            .profile
            .parts()
            .iter()
            .map(|part| part.source.to_string())
            .collect();
        parts.extend(records.chain(waiters));
        space_program(
            self.profile.urn(),
            &self.profile.constructor(SpaceQualifier::Temp),
            &parts.join(" |\n"),
        )
    }
}

/// Changed by decision 146: the rows of the profiles give the stores and the disciplines. A
/// case draws one store row that takes values and one discipline row without a query.
fn sweep_cases() -> impl Strategy<Value = SweepCase> {
    let profiles = Profiles::built_in();
    let store = Union::new(profiles.value_stores().into_iter().map(Just));
    let discipline = Union::new(profiles.plain_disciplines().into_iter().map(Just));
    (store, discipline, 0usize..3, 0usize..3).prop_map(
        move |(store, discipline, records, waiters)| SweepCase {
            profile: profiles.family(store.name, discipline.name),
            records,
            waiters,
        },
    )
}

#[test]
fn prop_sweep_complete() {
    check(runtime_config(), sweep_cases(), |case| {
        let term = case.term();
        tokio_runtime().block_on(async {
            let played = fresh_play(&term, AMPLE_LIMIT).await;
            if !played.residue.is_empty() {
                return Err(TestCaseError::fail(format!(
                    "{case:?}: volatile residue {:?}",
                    played.residue
                )));
            }
            let certification = certify(&played, &term, AMPLE_LIMIT).await;
            assert_reproduces(&format!("{case:?}"), &played, &certification);
            Ok(())
        })
    });
}
