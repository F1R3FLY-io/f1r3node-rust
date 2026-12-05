//! The kind kit (decision 146, finding F11): the cross-cutting checks of a space family, each
//! in one copy.
//!
//! A check reads the texts of a family from its profile (`support::family_programs`), and it
//! reads the family and its qualifiers from the registry. The pinned tests of the suites call
//! the checks for the built-in families. A kind calls [`run`] with its rows and its families,
//! and so it gets each check with one line.
//!
//! | Check | Property |
//! |---|---|
//! | [`check_registry`] | The registry passes its check. Its URNs, ops and body refs are unique, and each registered family has a profile. |
//! | [`check_play_replay`] | The family program plays without error and delivers each part, and native replay reproduces the play. |
//! | [`check_qualifiers`] | The factory takes exactly the qualifiers that the registry gives the family, and a `temp` space leaves no channel. |
//! | [`check_checkpoint_reset`] | A reset and a restart restore the stored state, and block 2 has one outcome and cost, warm and cold. |
//! | [`check_merge`] | The log of each deploy covers its writes. On a store with the routed layout, two branches merge or race as the counter of the discipline says. |
//! | [`check_cost`] | Replay gives the cost of play, each COMM has one record, and warm equals cold. |
//!
//! The host cost differentials of the single disciplines stay in their own suites, because each
//! needs one host program for its discipline.
//!
//! The module names no built-in store and no built-in discipline (decision 126 in tests). Only
//! the rows of `Profiles::built_in` name them. The conformance kit of the reference agent is
//! another kit (`family_programs::kit_deploys`).

use std::collections::BTreeSet;

use models::rhoapi::expr::ExprInstance;
use models::rhoapi::{Expr, Par};
use models::rust::reified::builders;
use models::rust::reified::encoding::encode_params;
use models::rust::reified::params::SendParam;
use models::rust::space_factory_urn::SpaceQualifier;
use models::rust::utils::{new_elist_par, new_gbool_par, new_gint_par, new_gstring_par};
use rholang::rust::interpreter::accounting::authority::AuthorityByteEventKind;
use rholang::rust::interpreter::accounting::byte_accounting::ByteCharge;
use rholang::rust::interpreter::accounting::{NativeBudgetRecording, NativeOperationRecord};
use rholang::rust::interpreter::spaces::allocator;
use rholang::rust::interpreter::spaces::errors::SpaceError;
use rholang::rust::interpreter::spaces::factory::constructor::FactoryConstructor;
use rholang::rust::interpreter::spaces::families::{check_space_kinds, kind_processes, Family};
use rholang::rust::interpreter::spaces::namespace::{self, Durability, NativeSpace};
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::hashing::stable_hash_provider::hash;
use rspace_plus_plus::rspace::merger::event_log_index::EventLogIndex;
use rspace_plus_plus::rspace::merger::merging_logic::{conflict_reason, conflicts, depends};
use rspace_plus_plus::rspace::trace::event::{Event, IOEvent};

use super::coverage::assert_merge_reproduces;
use super::family_programs::{
    space_program, KindProfile, Payload, Profiles, StoredFamily, CONFIG_CALL,
};
use super::merge::{index, merged_root, touching, without_channels};
use super::native::{
    assert_reproduces, certify, footprint_channels, is_space_row, native_play, unordered_log,
    NativeChain, Played, AMPLE_LIMIT, OUT,
};
use super::session::{counter_channel, data_channel, native, space_counter_channel, Injections};

// ─── The registry ──────────────────────────────────────────────────────────────────────────────

/// The registry check of a kind (decision 146). The registry passes its own check
/// (`check_space_kinds`). The URNs, the ops and the body refs of the factories and of the kind
/// processes are unique. Each factory has the URN of its family, and each key of a constructor
/// schema has a value rule. Each registered family has a profile in `profiles`, so no family
/// misses the checks of the kit. The unit test `space_kind_registry_holds_the_wired_families`
/// of `spaces/families.rs` is the model of the loop.
pub fn check_registry(profiles: &Profiles) {
    assert_eq!(check_space_kinds(), Ok(()));
    let channels = Family::registered()
        .map(Family::factory)
        .chain(kind_processes().map(|process| process.channel));
    let mut urns = BTreeSet::new();
    let mut ops = BTreeSet::new();
    let mut bodies = BTreeSet::new();
    for channel in channels {
        assert!(urns.insert(channel.urn), "{}", channel.urn);
        assert!(ops.insert(channel.op), "{}", channel.urn);
        assert!(bodies.insert(channel.body_ref()), "{}", channel.urn);
    }
    for family in Family::registered() {
        assert_eq!(family.factory().urn, family.urn().to_string(), "{family:?}");
        for key in family.constructor_schema() {
            assert!(family.param_rule(key).is_some(), "{family:?} {key}");
        }
    }
    assert_eq!(
        profiles.missing(),
        Vec::<String>::new(),
        "each registered family has a profile"
    );
}

// ─── Plays and deliveries ──────────────────────────────────────────────────────────────────────

/// True when some output of `played` carries the label `label`.
pub fn delivers(played: &Played, label: &str) -> bool {
    let quoted = format!("\"{label}\"");
    played.outputs.iter().any(|output| output.contains(&quoted))
}

/// Added by decision 93 (decision 111): the labels of the deliveries `[label, …]` on [`OUT`]
/// after `played`, in bytewise order.
pub fn labels(played: &Played) -> Vec<String> {
    let mut labels: Vec<String> = played
        .out
        .iter()
        .flatten()
        .filter_map(|value| match value.exprs.as_slice() {
            [Expr {
                expr_instance: Some(ExprInstance::EListBody(list)),
            }] => match list.ps.first()?.exprs.as_slice() {
                [Expr {
                    expr_instance: Some(ExprInstance::GString(label)),
                }] => Some(label.clone()),
                _ => None,
            },
            _ => None,
        })
        .collect();
    labels.sort();
    labels
}

/// Plays `term` natively, checks that the hot store holds no volatile channel after it, and
/// certifies it.
pub async fn play_and_certify(label: &str, term: &str) -> Played {
    play_and_certify_at(label, term, AMPLE_LIMIT).await
}

/// Added by decision 146: [`play_and_certify`] with the phlo limit `limit`. A program of units
/// plays at the limit of its profile.
pub async fn play_and_certify_at(label: &str, term: &str, limit: u64) -> Played {
    let played = native_play(term, limit).await;
    assert!(
        played.residue.is_empty(),
        "{label}: the sweep leaves no volatile channel: {:?}",
        played.residue
    );
    let certification = certify(&played, term, limit).await;
    assert_reproduces(label, &played, &certification);
    played
}

/// The budget recording of `played`.
pub fn recording(played: &Played) -> &NativeBudgetRecording {
    played
        .result
        .native_budget_recording
        .as_ref()
        .expect("native play records its budget")
}

/// The rows of the journal of `played`.
pub fn journal(played: &Played) -> &[NativeOperationRecord] {
    played
        .result
        .native_operation_recording
        .as_deref()
        .expect("native play records its operations")
}

/// Plays `term` natively at the phlo limit `limit`, and checks that the play has no error and
/// delivers each label of `wanted`. It does not certify the play.
pub async fn play_delivering(label: &str, term: &str, limit: u64, wanted: &[&str]) -> Played {
    let played = native_play(term, limit).await;
    assert!(
        played.result.errors.is_empty(),
        "{label}: native play fails: {:?}",
        played.result.errors
    );
    for wanted in wanted {
        assert!(
            delivers(&played, wanted),
            "{label}: the program delivers {wanted}: {:?}",
            played.outputs
        );
    }
    played
}

/// Plays `term` natively, checks that it delivers each label of `wanted`, and certifies it. A
/// suite checks a program of its own with it, for example a query shape of one discipline.
pub async fn check_play(label: &str, term: &str, wanted: &[&str]) -> Played {
    let played = play_delivering(label, term, AMPLE_LIMIT, wanted).await;
    let certification = certify(&played, term, AMPLE_LIMIT).await;
    assert_reproduces(label, &played, &certification);
    played
}

/// Plays the program of the family of `profile` with `qualifier`, and checks its native replay
/// against the play. The play has no error, and it delivers the take and the peek of its
/// discipline, its join and the result of its store. A `default` play also stages its space
/// operations in the journal: at least ten rows, which the three parts of a family program
/// give. A `temp` or `seq` play also leaves no volatile channel.
pub async fn check_play_replay(profile: &KindProfile, qualifier: SpaceQualifier) {
    let (term, limit) = (profile.program(qualifier), profile.limit());
    match qualifier {
        SpaceQualifier::Default => {
            let label = profile.label();
            let played = play_delivering(&label, &term, limit, &profile.wanted()).await;
            let space_rows = journal(&played)
                .iter()
                .filter(|row| is_space_row(row))
                .count();
            assert!(
                space_rows >= 10,
                "{label}: the journal holds the staged space operations ({space_rows})"
            );
            let certification = certify(&played, &term, limit).await;
            assert_reproduces(&label, &played, &certification);
        }
        SpaceQualifier::Temp | SpaceQualifier::Seq => {
            let label = format!("{qualifier} {}", profile.label());
            let played = play_and_certify_at(&label, &term, limit).await;
            assert!(
                played.result.errors.is_empty(),
                "{label}: native play fails: {:?}",
                played.result.errors
            );
            for wanted in profile.wanted() {
                assert!(
                    delivers(&played, wanted),
                    "{label}: the program delivers {wanted}: {:?}",
                    played.outputs
                );
            }
        }
    }
}

// ─── Qualifiers ────────────────────────────────────────────────────────────────────────────────

/// The named params of the params text `params` of a row: pairs `key=value` with `, ` between
/// them. A value is an integer, a flag or a text in double quotes.
fn named_params(params: &str) -> Vec<SendParam> {
    params
        .split(", ")
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            let (key, value) = pair
                .split_once('=')
                .unwrap_or_else(|| panic!("{pair}: a param is a pair key=value"));
            let quoted = value
                .strip_prefix('"')
                .and_then(|text| text.strip_suffix('"'));
            let value = match (value.parse::<i64>(), value.parse::<bool>(), quoted) {
                (Ok(integer), _, _) => new_gint_par(integer, Vec::new(), false),
                (Err(_), Ok(flag), _) => new_gbool_par(flag, Vec::new(), false),
                (Err(_), Err(_), Some(text)) => {
                    new_gstring_par(text.to_string(), Vec::new(), false)
                }
                (Err(_), Err(_), None) => {
                    panic!("{pair}: the value of a param is an integer, a flag or a quoted text")
                }
            };
            SendParam::Named(key.to_string(), value)
        })
        .collect()
}

/// The constructor list `[qualifier, PARAMS?]` of the family of `profile`, with `extra` and the
/// params of its rows.
pub fn constructor(profile: &KindProfile, qualifier: SpaceQualifier, extra: Vec<SendParam>) -> Par {
    let mut params = extra;
    params.extend(named_params(&profile.params()));
    let mut ctor = vec![new_gstring_par(
        qualifier.as_str().to_string(),
        Vec::new(),
        false,
    )];
    if let Some(params) = builders::send_params(params).expect("valid params") {
        if let Some(tuple) = encode_params(&params).expect("valid params") {
            ctor.push(tuple);
        }
    }
    new_elist_par(ctor, Vec::new(), false, None, Vec::new(), false)
}

/// The qualifier matrix of the factory of the family of `profile`. The constructor check takes
/// each qualifier that the registry gives the family. It refuses each other qualifier with
/// `BadConstructorArgument`, and the message names the store.
pub fn check_qualifier_matrix(profile: &KindProfile) {
    let family = profile.family.urn();
    let (taken, refused): (Vec<SpaceQualifier>, Vec<SpaceQualifier>) = SpaceQualifier::ALL
        .into_iter()
        .partition(|qualifier| profile.family.supports_qualifier(*qualifier));
    for qualifier in taken {
        let validated =
            FactoryConstructor::validate(family, &constructor(profile, qualifier, Vec::new()))
                .unwrap_or_else(|error| panic!("{family} {qualifier}: {error:?}"));
        assert_eq!(validated.qualifier, qualifier, "{family}");
    }
    for qualifier in refused {
        assert_eq!(
            FactoryConstructor::validate(family, &constructor(profile, qualifier, Vec::new())),
            Err(SpaceError::BadConstructorArgument(format!(
                "the {} outer store does not take the {qualifier} qualifier",
                family.outer.as_str()
            ))),
            "{family} {qualifier}"
        );
    }
}

/// The program of the family of `profile` leaves records or waiters behind. With `default` they
/// stay on durable space channels. With `temp` the sweep removes them, and no space channel
/// remains. Both residues are read from the hot store after the evaluation and before the
/// checkpoint.
pub async fn check_sweep(profile: &KindProfile) {
    let label = profile.label();
    let durable = native_play(&profile.program(SpaceQualifier::Default), profile.limit()).await;
    assert!(
        durable.result.errors.is_empty(),
        "{label}: {:?}",
        durable.result.errors
    );
    assert!(
        !durable.durable.is_empty(),
        "{label}: the default program leaves records or waiters"
    );
    let ephemeral = play_and_certify_at(
        &label,
        &profile.program(SpaceQualifier::Temp),
        profile.limit(),
    )
    .await;
    assert!(
        ephemeral.durable.is_empty(),
        "{label}: a temp space writes no durable space channel: {:?}",
        ephemeral.durable
    );
}

/// The qualifiers of the family of `profile`. The check runs the matrix of its factory
/// ([`check_qualifier_matrix`]). It also runs the sweep of its `temp` program ([`check_sweep`])
/// when its program plays with `default` and with `temp`.
pub async fn check_qualifiers(profile: &KindProfile) {
    check_qualifier_matrix(profile);
    if profile.plays(SpaceQualifier::Default) && profile.plays(SpaceQualifier::Temp) {
        check_sweep(profile).await;
    }
}

// ─── Stored state: checkpoint, reset and restart ───────────────────────────────────────────────

/// Plays `term` on `chain` with the random state of `label` and the injected ids `injections`.
/// It then checks that the hot store holds no volatile channel, and certifies the play.
pub async fn play_certified(
    chain: &mut NativeChain,
    term: &str,
    label: &str,
    injections: &Injections,
) -> Played {
    let played = chain
        .play_with(term, label, AMPLE_LIMIT, injections.clone())
        .await;
    assert!(
        played.residue.is_empty(),
        "{label}: the sweep leaves no volatile channel: {:?}",
        played.residue
    );
    let certification = certify(&played, term, AMPLE_LIMIT).await;
    assert_reproduces(label, &played, &certification);
    played
}

/// Plays `term` like [`play_certified`], with no injected id, and checks that the deploy has no
/// error.
pub async fn play_clean(chain: &mut NativeChain, term: &str, label: &str) -> Played {
    let played = play_certified(chain, term, label, &Injections::new()).await;
    assert!(
        played.result.errors.is_empty(),
        "{label}: the deploy fails: {:?}",
        played.result.errors
    );
    played
}

/// Checks that the cold play `cold` equals the warm play `warm` from the same pre-state (RH-1,
/// RH-4, decision 93). The plays have the same errors, post-state root, outputs, and events in
/// any order. They have the same cost vector, with the budget attempts in any order.
pub fn assert_same_play(label: &str, warm: &Played, cold: &Played) {
    assert_eq!(cold.result.errors, warm.result.errors, "{label}: errors");
    assert_eq!(cold.root, warm.root, "{label}: post-state root");
    assert_eq!(
        unordered_log(&cold.log),
        unordered_log(&warm.log),
        "{label}: the events in any order"
    );
    assert_eq!(cold.outputs, warm.outputs, "{label}: outputs");
    assert_eq!(
        cold.result.native_phlo_usage, warm.result.native_phlo_usage,
        "{label}: phlo usage"
    );
    assert_eq!(
        recording(cold).used,
        recording(warm).used,
        "{label}: budget usage"
    );
    assert_eq!(
        attempt_multiset(cold),
        attempt_multiset(warm),
        "{label}: budget attempts in any order"
    );
}

/// Added by decision 93 (decision 111): the budget attempts of the cost vector of `played`, as
/// sorted Debug forms.
pub fn attempt_multiset(played: &Played) -> Vec<String> {
    let mut attempts: Vec<String> = cost_vector(played)
        .attempts
        .iter()
        .map(|attempt| format!("{attempt:?}"))
        .collect();
    attempts.sort_unstable();
    attempts
}

/// The numeric cost vector of a play, which does not name channels. It holds the phlo usage and
/// the budget usage. It also holds the grant, the kind and the measurement of each budget
/// attempt, and the number of journal rows.
#[derive(Debug, PartialEq, Eq)]
pub struct CostVector {
    pub phlo: Option<u64>,
    pub used: u64,
    pub attempts: Vec<(bool, AuthorityByteEventKind, Option<ByteCharge>)>,
    pub rows: usize,
}

/// The cost vector of `played`, from its phlo usage, its budget recording and its journal.
pub fn cost_vector(played: &Played) -> CostVector {
    let recording = recording(played);
    CostVector {
        phlo: played.result.native_phlo_usage,
        used: recording.used,
        attempts: recording
            .attempts
            .iter()
            .map(|attempt| {
                (
                    attempt.granted,
                    attempt.observation.kind,
                    attempt.observation.measurement,
                )
            })
            .collect(),
        rows: journal(played).len(),
    }
}

/// The elements of the list `par`, when it is one list.
pub fn list(par: &Par) -> Option<&Vec<Par>> {
    match par.exprs.as_slice() {
        [expr] => match &expr.expr_instance {
            Some(ExprInstance::EListBody(list)) => Some(&list.ps),
            _ => None,
        },
        _ => None,
    }
}

/// The text of the string `par`, when it is one string.
pub fn string(par: &Par) -> Option<&str> {
    match par.exprs.as_slice() {
        [expr] => match &expr.expr_instance {
            Some(ExprInstance::GString(text)) => Some(text.as_str()),
            _ => None,
        },
        _ => None,
    }
}

/// The values that `played` holds on [`OUT`] under the owner `owner` and the label `what`: the
/// elements after the label of each pair `[owner, [what, …]]`.
pub fn delivered(played: &Played, owner: &str, what: &str) -> Vec<Vec<Par>> {
    played
        .out
        .iter()
        .filter_map(|pars| {
            let [pair] = pars.as_slice() else {
                return None;
            };
            let [first, inner] = list(pair)?.as_slice() else {
                return None;
            };
            (string(first)? == owner).then_some(())?;
            let (head, rest) = list(inner)?.split_first()?;
            (string(head)? == what).then(|| rest.to_vec())
        })
        .collect()
}

/// The channels of the space rows of `played`: every channel that its space transactions lock,
/// decoded from the footprints of its journal rows.
pub fn space_footprint(played: &Played) -> BTreeSet<Par> {
    journal(played)
        .iter()
        .filter(|row| is_space_row(row))
        .flat_map(footprint_channels)
        .collect()
}

/// The state of the space channels `channels` that `chain` reads. Each channel gives the Debug
/// forms of its data and of its waiting continuations, each sorted.
pub async fn snapshot(
    chain: &NativeChain,
    channels: &BTreeSet<Par>,
) -> Vec<(String, Vec<String>, Vec<String>)> {
    let mut state = Vec::with_capacity(channels.len());
    for channel in channels {
        let mut data: Vec<String> = chain
            .data(channel)
            .await
            .iter()
            .map(|datum| format!("{datum:?}"))
            .collect();
        data.sort_unstable();
        let mut waiters: Vec<String> = chain
            .waiters(channel)
            .await
            .iter()
            .map(|waiter| format!("{waiter:?}"))
            .collect();
        waiters.sort_unstable();
        state.push((format!("{channel:?}"), data, waiters));
    }
    state
}

/// Plays block 1 of each family of `families` on a new chain, and returns the chain and the
/// root of block 1.
pub async fn stored_chain(families: &[StoredFamily]) -> (NativeChain, Blake2b256Hash) {
    let mut chain = NativeChain::new().await;
    let mut root = None;
    for family in families {
        let played = play_clean(
            &mut chain,
            &family.creation(),
            &format!("create {}", family.label),
        )
        .await;
        root = Some(played.root);
    }
    (chain, root.expect("block 1 creates the stored families"))
}

/// Added by decision 93 (decision 111): block 2 of each family of `families`, warm and cold
/// (RH-1). Each play certifies, and the cold play delivers `config`, `take` and `fired`. Plays
/// with the same events in any order have the same outcome and cost vector. The result is the
/// number of such families.
pub async fn lazy_attach_run(families: &[StoredFamily]) -> usize {
    let mut compared = 0;
    let (mut warm, root) = stored_chain(families).await;
    let mut cold = warm.restarted(&root).await;
    assert!(
        cold.space_channels(Durability::Durable).await.is_empty(),
        "a restarted runtime holds no space channel before its first operation"
    );
    for family in families {
        let label = format!("touch {}", family.label);
        let term = family.touching();
        let warm_run = play_clean(&mut warm, &term, &label).await;
        let cold_run = play_clean(&mut cold, &term, &label).await;
        for what in ["config", "take", "fired"] {
            assert_eq!(
                delivered(&cold_run, family.label, what).len(),
                1,
                "{label}: the cold runtime delivers {what}: {:?}",
                cold_run.outputs
            );
        }
        if unordered_log(&cold_run.log) == unordered_log(&warm_run.log) {
            assert_same_play(&label, &warm_run, &cold_run);
            compared += 1;
        }
    }
    compared
}

/// Added by decision 93 (decision 111): the reset to the root of block 1 of each family of
/// `families` (RH-2). The reset restores the state of block 1, and a restarted runtime reads it.
/// Both plays of block 2 certify. Plays with the same events in any order have the same outcome
/// and cost vector. The result is the number of such families.
pub async fn checkpoint_reset_run(families: &[StoredFamily]) -> usize {
    let mut compared = 0;
    for family in families {
        let label = family.label;
        let mut chain = NativeChain::new().await;
        let created = play_clean(&mut chain, &family.creation(), "create").await;
        let root = created.root.clone();
        // The space channels of block 2, from a play on a restarted runtime that the test then
        // drops.
        let mut probe = chain.restarted(&root).await;
        let probed = play_clean(&mut probe, &family.touching(), "touch").await;
        let channels = space_footprint(&probed);
        assert!(
            !channels.is_empty(),
            "{label}: block 2 locks space channels"
        );
        let before = snapshot(&chain, &channels).await;
        assert!(
            before.iter().any(|(_, data, _)| !data.is_empty())
                && before.iter().any(|(_, _, waiters)| !waiters.is_empty()),
            "{label}: block 1 leaves records and a waiter on the channels of block 2"
        );
        let first = play_clean(&mut chain, &family.touching(), "touch").await;
        assert_ne!(
            snapshot(&chain, &channels).await,
            before,
            "{label}: block 2 changes the space"
        );
        chain.reset(&root).await;
        assert_eq!(
            snapshot(&chain, &channels).await,
            before,
            "{label}: the reset restores the state of block 1"
        );
        let again = play_clean(&mut chain, &family.touching(), "touch").await;
        if unordered_log(&again.log) == unordered_log(&first.log) {
            assert_same_play(&format!("{label}: block 2 after the reset"), &first, &again);
            compared += 1;
        }
        let restarted = chain.restarted(&root).await;
        assert_eq!(
            snapshot(&restarted, &channels).await,
            before,
            "{label}: a restarted runtime reads the state of block 1"
        );
    }
    compared
}

/// Restored handles: each family of `families` gets the handle calls `config` and `gensym`
/// through its stored handle. A call costs the same on the runtime `warm`, which created the
/// spaces, and on a restarted runtime. Each play starts at `root`, the root of block 1.
pub async fn check_restored_handles(
    warm: &mut NativeChain,
    root: &Blake2b256Hash,
    families: &[StoredFamily],
) {
    for family in families {
        for (method, body) in [
            ("config", CONFIG_CALL),
            ("gensym", r#"for (n <- space!?("gensym")) { n!(1) }"#),
        ] {
            let label = format!("{} {method}", family.label);
            let term = family.with_stash(body);
            warm.reset(root).await;
            let warm_run = play_clean(warm, &term, &label).await;
            let mut cold = warm.restarted(root).await;
            let cold_run = play_clean(&mut cold, &term, &label).await;
            assert_same_play(&label, &warm_run, &cold_run);
        }
    }
}

/// The stored state of the family of `profile` across a checkpoint, a reset and a restart. Its
/// stored family runs the reset ([`checkpoint_reset_run`]), the lazy attach
/// ([`lazy_attach_run`]) and the restored handles ([`check_restored_handles`]). A profile
/// without a stored family has no stored state to check.
pub async fn check_checkpoint_reset(profile: &KindProfile) {
    let Some(family) = profile.stored() else {
        return;
    };
    let families = [family];
    checkpoint_reset_run(&families).await;
    lazy_attach_run(&families).await;
    let (mut warm, root) = stored_chain(&families).await;
    check_restored_handles(&mut warm, &root, &families).await;
}

// ─── Cost ──────────────────────────────────────────────────────────────────────────────────────

/// The produce, consume and COMM events of `log`.
pub fn event_counts(log: &[Event]) -> (usize, usize, usize) {
    log.iter().fold(
        (0, 0, 0),
        |(produces, consumes, comms), event| match event {
            Event::IoEvent(IOEvent::Produce(_)) => (produces + 1, consumes, comms),
            Event::IoEvent(IOEvent::Consume(_)) => (produces, consumes + 1, comms),
            Event::Comm(_) => (produces, consumes, comms + 1),
        },
    )
}

/// Added by decision 93 (decision 111): the charges of the program of the family of `profile`
/// with each qualifier of `qualifiers` (QT-3, QF-7). Each play certifies, so replay gives the
/// cost of play. It pays phlo and delivers an allowed label set. Each COMM of its log is a
/// journal row with a COMM record, which links to its charge. The messages start with `label`.
pub async fn check_cost_charged(profile: &KindProfile, label: &str, qualifiers: &[SpaceQualifier]) {
    let mut plays = Vec::with_capacity(qualifiers.len());
    for &qualifier in qualifiers {
        let play_label = match qualifier {
            SpaceQualifier::Temp => label.to_string(),
            SpaceQualifier::Default | SpaceQualifier::Seq => format!("{label} {qualifier}"),
        };
        let played =
            play_and_certify_at(&play_label, &profile.program(qualifier), profile.limit()).await;
        plays.push((played, qualifier));
    }
    for (played, qualifier) in &plays {
        let usage = played
            .result
            .native_phlo_usage
            .expect("native play reports its usage");
        assert!(usage > 0, "{label}: a {qualifier} program pays phlo");
        assert!(
            profile.allows(&labels(played)),
            "{label}: the {qualifier} program delivers {:?}",
            labels(played)
        );
        let rows = played
            .result
            .native_operation_recording
            .as_deref()
            .expect("native play records its operations");
        let (_, _, comms) = event_counts(&played.log);
        assert_eq!(
            comms,
            rows.iter().filter(|row| row.comm.is_some()).count(),
            "{label}: each COMM of the {qualifier} log has a COMM record in its journal"
        );
    }
}

/// Block 1 of the warm and cold check of the family of `profile`. It is the family program
/// without its store part. It stores the space and the names `a` to `e` on the stash channel of
/// the family.
pub fn family_creation(profile: &KindProfile) -> String {
    space_program(
        profile.urn(),
        &profile.constructor(SpaceQualifier::Default),
        &format!(
            r#"@"{}"!(*space, *a, *b, *c, *d, *e) | {} | {}"#,
            family_stash(profile),
            profile.discipline.part.source,
            profile.discipline.join.source
        ),
    )
}

/// The public channel that holds the space and the names of [`family_creation`].
pub fn family_stash(profile: &KindProfile) -> String {
    format!(
        "rrs-p7-family-{}-{}",
        profile.store.name, profile.discipline.name
    )
}

/// Block 2 of the warm and cold check of the family of `profile`, over the stored space and
/// names. It runs the handle call `config`, the take of the discipline row, which stores one
/// record back, and the store part of the family program.
pub fn family_touch(profile: &KindProfile) -> String {
    format!(
        r#"new out in {{
  for (space, a, b, c, d, e <<- @"{stash}") {{
    {CONFIG_CALL} |
    {again} |
    {part}
  }} |
  for (@value <= out) {{ @"{OUT}"!(value) }}
}}"#,
        stash = family_stash(profile),
        again = profile.discipline.again,
        part = profile.store.part.source,
    )
}

/// Added by decision 93 (decision 111): block 2 of the family of `profile`, warm and cold (RH-1,
/// RH-4). Both plays deliver the same labels. Plays with the same events in any order have the
/// same outcome and cost vector. The result is true when the plays log the same events.
pub async fn check_warm_cold(profile: &KindProfile) -> bool {
    let label = profile.label();
    let mut warm = NativeChain::new().await;
    let created = play_clean(
        &mut warm,
        &family_creation(profile),
        &format!("{label} create"),
    )
    .await;
    let mut cold = warm.restarted(&created.root).await;
    let term = family_touch(profile);
    let warm_run = play_clean(&mut warm, &term, &label).await;
    let cold_run = play_clean(&mut cold, &term, &label).await;
    assert_eq!(
        labels(&cold_run),
        labels(&warm_run),
        "{label}: the deliveries, warm and cold"
    );
    let same_events = unordered_log(&cold_run.log) == unordered_log(&warm_run.log);
    if same_events {
        assert_same_play(&label, &warm_run, &cold_run);
    }
    same_events
}

/// The qualifiers with which the family program of `profile` plays, in the order of
/// `SpaceQualifier::ALL`. The registry gives them (`KindProfile::plays`).
fn played_qualifiers(profile: &KindProfile) -> Vec<SpaceQualifier> {
    SpaceQualifier::ALL
        .into_iter()
        .filter(|qualifier| profile.plays(*qualifier))
        .collect()
}

/// The cost of the family of `profile`, in three checks that are true for each kind. Replay
/// gives the cost of play, and each COMM has one record ([`check_cost_charged`]), with each
/// qualifier that the family program plays. A warm runtime and a cold runtime give one cost
/// ([`check_warm_cold`]), when the family keeps values in a durable space.
pub async fn check_cost(profile: &KindProfile) {
    check_cost_charged(profile, &profile.label(), &played_qualifiers(profile)).await;
    if profile.durable() {
        check_warm_cold(profile).await;
    }
}

// ─── Merge of two branches ─────────────────────────────────────────────────────────────────────

/// The prefix of the public channels that hold the handles of the spaces of block 1.
pub const HANDLE: &str = "rrs-p9-handle";

/// The prefix of the public channels that hold the names of the spaces of block 1.
pub const NAMES: &str = "rrs-p9-names";

/// The slots of a space of block 1, as the deploys bind them.
pub const SLOT_A: usize = 0;
pub const SLOT_B: usize = 1;
pub const SLOT_C: usize = 2;
pub const SLOT_D: usize = 3;

/// A send of `[label, value]` to the public channel [`OUT`].
pub fn out(label: &str, value: &str) -> String { format!("@\"{OUT}\"!([\"{label}\", {value}])") }

/// The deploy of block 1 that creates a space with the factory `urn` and the constructor
/// arguments `ctor`. It draws the names `a` to `d` from the space. The handle goes to
/// `@"rrs-p9-handle-{stash}"` and the names go to `@"rrs-p9-names-{stash}"`.
pub fn setup_program(urn: &str, ctor: &str, stash: usize) -> String {
    format!(
        r#"new factory(`{urn}`) in {{
  for (space <- factory!?({ctor})) {{
    for (a <- space!?("gensym")) {{
      for (b <- space!?("gensym")) {{
        for (c <- space!?("gensym")) {{
          for (d <- space!?("gensym")) {{
            @"{HANDLE}-{stash}"!(*space) | @"{NAMES}-{stash}"!(*a, *b, *c, *d)
          }}
        }}
      }}
    }}
  }}
}}"#
    )
}

/// `body` with the handle and the names of the first space of block 1 bound to `space` and `a`
/// to `d`. The space `i > 0` binds `space{i+1}` and `a{i+1}` to `d{i+1}`.
pub fn with_names(body: &str, spaces: usize) -> String {
    let mut term = body.to_string();
    for stash in (0..spaces).rev() {
        let suffix = match stash {
            0 => String::new(),
            other => (other + 1).to_string(),
        };
        term = format!(
            "for (space{suffix} <<- @\"{HANDLE}-{stash}\") {{ for (a{suffix}, b{suffix}, c{suffix}, d{suffix} <<- @\"{NAMES}-{stash}\") {{\n{term}\n}} }}"
        );
    }
    term
}

/// The second deploy of block 1 of a merge row of the family of `profile`. It leaves a record
/// on `a`, a persistent waiter on `b` and a linear waiter on `c`. It writes and takes on `d`. So
/// the collection of `d` exists at R1, with its counter for an ordered discipline, and holds no
/// record. A persistent waiter takes no query, because only a linear bind takes a query in
/// source text (`syntax-contract.md`).
pub fn merge_seed(profile: &KindProfile) -> String {
    format!(
        "a!({value}) | for (@v <= b) {{ {each} }} | for (@v <- c{query}) {{ {once} }} | d!({value}) | for (@_ <- d{query}) {{ Nil }}",
        value = profile.discipline.values[0],
        query = profile.discipline.query,
        each = out("each", "v"),
        once = out("once", "v"),
    )
}

/// A take of one record of the slot `slot` of a merge row of the family of `profile`, which
/// delivers it with the label `label`.
pub fn merge_take(profile: &KindProfile, slot: &str, label: &str) -> String {
    format!(
        "for (@x <- {slot}{query}) {{ {deliver} }}",
        query = profile.discipline.query,
        deliver = out(label, "x")
    )
}

/// The checks of each deploy of the merge checks. The deploy succeeds, and the sweep leaves no
/// volatile channel. No mergeable channel is a Reified channel (item 19). The merge of its log
/// over its pre-state gives its post-state (A4).
pub fn check_deploy(played: &Played, label: &str) {
    assert!(
        played.result.errors.is_empty(),
        "{label}: the deploy fails: {:?}",
        played.result.errors
    );
    assert!(
        played.residue.is_empty(),
        "{label}: the sweep leaves no volatile channel: {:?}",
        played.residue
    );
    for channel in played.result.mergeable.keys() {
        assert!(
            namespace::reified_id_of(channel).is_none(),
            "{label}: a Reified channel is mergeable: {channel:?}"
        );
    }
    assert_merge_reproduces(label, played);
}

/// Plays `term` on `chain` with the label `label` and the phlo limit `limit`, and checks it with
/// [`check_deploy`].
pub async fn play_checked(chain: &mut NativeChain, term: &str, label: &str, limit: u64) -> Played {
    let played = chain.play(term, label, limit).await;
    check_deploy(&played, label);
    played
}

/// The one value of the one datum on a public channel.
pub fn sole(mut data: Vec<Vec<Par>>, what: &str) -> Par {
    assert_eq!(data.len(), 1, "one datum holds the {what}");
    let mut pars = data.remove(0);
    assert_eq!(pars.len(), 1, "the datum of the {what} holds one value");
    pars.remove(0)
}

/// The labels `expected`, in bytewise order.
pub fn expect(expected: &[&str]) -> Vec<String> {
    let mut labels: Vec<String> = expected.iter().map(|label| label.to_string()).collect();
    labels.sort();
    labels
}

/// True when the merge index `index` holds an event on the channel with the hash `channel`.
pub fn index_touches(index: &EventLogIndex, channel: &Blake2b256Hash) -> bool {
    index
        .produces_linear
        .0
        .iter()
        .chain(index.produces_persistent.0.iter())
        .chain(index.produces_consumed.0.iter())
        .chain(index.produces_peeked.0.iter())
        .any(|produce| produce.channel_hash == *channel)
        || index
            .consumes_linear_and_peeks
            .0
            .iter()
            .chain(index.consumes_persistent.0.iter())
            .chain(index.consumes_produced.0.iter())
            .any(|consume| consume.channel_hashes.contains(channel))
}

/// A chain with the spaces of block 1 at their checkpoint root R1.
pub struct Rig {
    pub chain: NativeChain,
    pub spaces: Vec<(NativeSpace, Vec<Par>)>,
    pub root: Blake2b256Hash,
}

impl Rig {
    /// Block 1: one space for each `(urn, ctor)` pair, and the seed `seed` over the names of the
    /// spaces when it is not empty. The label `label` seeds the random states of block 1.
    pub async fn new(label: &str, spaces: &[(&str, &str)], seed: &str) -> Rig {
        let mut chain = NativeChain::new().await;
        let mut created = Vec::with_capacity(spaces.len());
        let mut root = None;
        for (stash, (urn, ctor)) in spaces.iter().enumerate() {
            let played = play_checked(
                &mut chain,
                &setup_program(urn, ctor, stash),
                &format!("{label}-setup-{stash}"),
                AMPLE_LIMIT,
            )
            .await;
            root = Some(played.root);
            let handle = sole(chain.values(&format!("{HANDLE}-{stash}")).await, "handle");
            let names = chain.values(&format!("{NAMES}-{stash}")).await;
            assert_eq!(names.len(), 1, "one datum holds the names");
            created.push((native(&handle), names[0].clone()));
        }
        if !seed.is_empty() {
            let played = play_checked(
                &mut chain,
                &with_names(seed, spaces.len()),
                &format!("{label}-seed"),
                AMPLE_LIMIT,
            )
            .await;
            root = Some(played.root);
        }
        Rig {
            chain,
            spaces: created,
            root: root.expect("block 1 plays a deploy"),
        }
    }

    /// One branch: `body` over the names, played from R1 with the label `label`.
    pub async fn branch(&mut self, body: &str, label: &str) -> Played {
        self.chain.reset(&self.root).await;
        let term = with_names(body, self.spaces.len());
        play_checked(&mut self.chain, &term, label, AMPLE_LIMIT).await
    }

    /// The serial run of `deploys` from R1, one deploy for each `(body, label)` pair, in order.
    /// Returns the post-state root.
    pub async fn serial(&mut self, deploys: &[(&str, &str)]) -> Blake2b256Hash {
        self.chain.reset(&self.root).await;
        let mut root = self.root.clone();
        for (body, label) in deploys {
            let term = with_names(body, self.spaces.len());
            root = play_checked(&mut self.chain, &term, label, AMPLE_LIMIT)
                .await
                .root;
        }
        root
    }

    /// The merge index of a log over R1.
    pub fn index(&self, log: &[Event]) -> EventLogIndex {
        index(&self.chain.history(), &self.root, log)
    }

    /// The channels on which two branch logs conflict.
    pub fn conflicts(&self, left: &[Event], right: &[Event]) -> BTreeSet<Blake2b256Hash> {
        conflicts(&self.index(left), &self.index(right))
            .0
            .into_iter()
            .collect()
    }

    /// The reason that the merger gives for the first conflict of two branch logs.
    pub fn reason(&self, left: &[Event], right: &[Event]) -> Option<String> {
        conflict_reason(&self.index(left), &self.index(right))
    }

    /// The merged state of two branches over R1.
    pub fn merged(&self, left: &Played, right: &Played) -> Blake2b256Hash {
        let (left_index, right_index) = (self.index(&left.log), self.index(&right.log));
        merged_root(&self.chain.history(), &self.root, &[
            (&left.root, &left_index),
            (&right.root, &right_index),
        ])
    }

    /// The hash of the data channel `D(sid,k)` of the slot `slot` of the space `space`.
    pub fn data(&self, space: usize, slot: usize) -> Blake2b256Hash {
        let (native, names) = &self.spaces[space];
        hash(&data_channel(*native, &names[slot]))
    }

    /// The hash of the counter channel `S(sid,k)` of the slot `slot` of the space `space`.
    pub fn counter(&self, space: usize, slot: usize) -> Blake2b256Hash {
        let (native, names) = &self.spaces[space];
        hash(&counter_channel(*native, &names[slot]))
    }

    /// The hash of the space counter `S(sid)` of the space `space`. A store that orders the
    /// whole space uses it as its token.
    pub fn token(&self, space: usize) -> Blake2b256Hash {
        hash(&space_counter_channel(self.spaces[space].0))
    }

    /// The hash of the allocator `A(sid)` of the space `space`, for a store that allocates its
    /// slots.
    pub fn allocator(&self, space: usize) -> Blake2b256Hash {
        hash(&allocator::allocator_channel(self.spaces[space].0))
    }

    /// The hashes of the space counter and of the slot counters of every space.
    pub fn counters(&self) -> Vec<Blake2b256Hash> {
        let mut counters = Vec::with_capacity(self.spaces.len() * 5);
        for space in 0..self.spaces.len() {
            counters.push(self.token(space));
            counters.extend((SLOT_A..=SLOT_D).map(|slot| self.counter(space, slot)));
        }
        counters
    }
}

/// The checks of a branch that writes, takes or fires on the slot `slot` of the first space.
/// Its log touches the slot, and it touches the counter of the slot exactly when the family is
/// ordered. Its merge index holds the events of the slot.
pub fn check_branch(rig: &Rig, branch: &Played, slot: usize, ordered: bool, label: &str) {
    let data = rig.data(0, slot);
    assert!(
        touching(&branch.log, &data) > 0,
        "{label}: the log touches the data channel of the slot"
    );
    if ordered {
        assert!(
            touching(&branch.log, &rig.counter(0, slot)) > 0,
            "{label}: the log touches the counter of the slot"
        );
    } else {
        for counter in rig.counters() {
            assert_eq!(
                touching(&branch.log, &counter),
                0,
                "{label}: an operation of an unordered family touches no counter"
            );
        }
    }
    assert!(
        index_touches(&rig.index(&branch.log), &data),
        "{label}: the merge index holds the events of the slot"
    );
}

/// A conflict-free row: the branches `left` and `right` merge with no conflict and no
/// dependency. The merged root is the root of both serial orders. Block 3, the program
/// `block3` over the names, then runs on the merged root in a restarted runtime and delivers the
/// labels `delivered` in all. Native replay reproduces it. Block 3 on the serial root certifies
/// and delivers the same labels. It gives the same root and phlo when both plays log the same
/// events in any order (decision 93).
pub async fn assert_merge_row(
    rig: &mut Rig,
    (left_body, right_body): (&str, &str),
    block3: &str,
    delivered: &[&str],
    label: &str,
) -> (Played, Played) {
    let left_label = format!("{label}-left");
    let right_label = format!("{label}-right");
    let left = rig.branch(left_body, &left_label).await;
    let right = rig.branch(right_body, &right_label).await;
    assert!(
        rig.conflicts(&left.log, &right.log).is_empty(),
        "{label}: the branches conflict: {:?}",
        rig.reason(&left.log, &right.log)
    );
    let (left_index, right_index) = (rig.index(&left.log), rig.index(&right.log));
    assert!(
        !depends(&left_index, &right_index) && !depends(&right_index, &left_index),
        "{label}: a branch depends on the other"
    );
    let merged = rig.merged(&left, &right);
    let serial = rig
        .serial(&[(left_body, &left_label), (right_body, &right_label)])
        .await;
    let reversed = rig
        .serial(&[(right_body, &right_label), (left_body, &left_label)])
        .await;
    assert_eq!(merged, serial, "{label}: the merge is the serial state");
    assert_eq!(
        merged, reversed,
        "{label}: the merge is the reversed serial state"
    );
    let block3_label = format!("{label}-block3");
    let term = with_names(block3, rig.spaces.len());
    let mut restarted = rig.chain.restarted(&merged).await;
    let on_merge = restarted
        .play_with(&term, &block3_label, AMPLE_LIMIT, Injections::new())
        .await;
    check_deploy(&on_merge, &block3_label);
    assert_eq!(
        labels(&on_merge),
        expect(delivered),
        "{label}: the deliveries after block 3 on the merged root"
    );
    let certification = certify(&on_merge, &term, AMPLE_LIMIT).await;
    assert_reproduces(&block3_label, &on_merge, &certification);
    rig.chain.reset(&serial).await;
    let on_serial = rig
        .chain
        .play_with(&term, &block3_label, AMPLE_LIMIT, Injections::new())
        .await;
    check_deploy(&on_serial, &block3_label);
    let certification = certify(&on_serial, &term, AMPLE_LIMIT).await;
    assert_reproduces(
        &format!("{block3_label} on the serial root"),
        &on_serial,
        &certification,
    );
    assert_eq!(
        labels(&on_serial),
        expect(delivered),
        "{label}: the deliveries after block 3 on the serial root"
    );
    if unordered_log(&on_merge.log) == unordered_log(&on_serial.log) {
        assert_eq!(
            on_merge.root, on_serial.root,
            "{label}: block 3 on the merged root and on the serial root"
        );
        assert_eq!(
            on_merge.result.native_phlo_usage, on_serial.result.native_phlo_usage,
            "{label}: the phlo of block 3 on the merged root and on the serial root"
        );
    }
    (left, right)
}

/// A conflict row: the branches `left` and `right` race in merge check #1 on exactly the
/// channels `expected`. Without the events of the channels `control`, when it is not empty, the
/// branches merge. Block 3, the program `block3` over the names, then runs on the root of the
/// left branch, and native replay reproduces it.
pub async fn assert_race_row(
    rig: &mut Rig,
    (left_body, right_body): (&str, &str),
    expected: BTreeSet<Blake2b256Hash>,
    control: &[Blake2b256Hash],
    block3: &str,
    label: &str,
) -> (Played, Played) {
    let left = rig.branch(left_body, &format!("{label}-left")).await;
    let right = rig.branch(right_body, &format!("{label}-right")).await;
    assert_eq!(
        rig.conflicts(&left.log, &right.log),
        expected,
        "{label}: the channels of the race"
    );
    let reason = rig.reason(&left.log, &right.log);
    assert!(
        reason
            .as_deref()
            .is_some_and(|reason| reason.starts_with("racesForSameIOEvent")),
        "{label}: merge check #1 finds the race: {reason:?}"
    );
    if !control.is_empty() {
        assert!(
            rig.conflicts(
                &without_channels(&left.log, control),
                &without_channels(&right.log, control)
            )
            .is_empty(),
            "{label}: without the events of the control channels the branches merge"
        );
    }
    rig.chain.reset(&left.root).await;
    let block3_label = format!("{label}-block3");
    let term = with_names(block3, rig.spaces.len());
    let on_left = play_checked(&mut rig.chain, &term, &block3_label, AMPLE_LIMIT).await;
    let certification = certify(&on_left, &term, AMPLE_LIMIT).await;
    assert_reproduces(&block3_label, &on_left, &certification);
    (left, right)
}

/// The rig of a merge row of the family of `profile`: one `default` space of the family, with
/// the seed of [`merge_seed`]. The label `label` seeds the random states of block 1.
pub async fn merge_rig(profile: &KindProfile, label: &str) -> Rig {
    Rig::new(
        label,
        &[(profile.urn(), &profile.constructor(SpaceQualifier::Default))],
        &merge_seed(profile),
    )
    .await
}

/// Both branches write the empty slot `d` of a space whose discipline uses no counter. So the
/// branches merge, and the merged root is the root of both serial orders. Block 3 takes the
/// records of both branches. When the two sample values of the discipline are equal, the
/// discipline holds them as one class. Then its first take retires both members, and its second
/// take waits.
pub async fn check_merge_unordered_writes(profile: &KindProfile) {
    let discipline = profile.discipline;
    let label = format!("rrs-p9-writes-{}", discipline.name);
    let mut rig = merge_rig(profile, &label).await;
    let left_body = format!("d!({})", discipline.values[0]);
    let right_body = format!("d!({})", discipline.values[1]);
    let (block3, delivered): (String, &[&str]) = match discipline.values[0] == discipline.values[1]
    {
        true => (
            format!(
                "for (@x <- d) {{ {} | for (@y <- d) {{ {} }} }}",
                out("class", "x"),
                out("again", "y")
            ),
            &["class"],
        ),
        false => (
            format!(
                "{} | {}",
                merge_take(profile, "d", "take"),
                merge_take(profile, "d", "take")
            ),
            &["take", "take"],
        ),
    };
    let (left, right) = assert_merge_row(
        &mut rig,
        (&left_body, &right_body),
        &block3,
        delivered,
        &label,
    )
    .await;
    for (branch, side) in [(&left, "left"), (&right, "right")] {
        check_branch(&rig, branch, SLOT_D, false, &format!("{label}-{side}"));
        assert_eq!(labels(branch), expect(&[]), "{label}-{side}: no delivery");
    }
}

/// Both branches write the empty slot `d` of a space whose discipline uses a counter. Each write
/// bumps the counter of `d`, so the branches race on it (M-1). In a second pair, the left
/// branch takes its own record after the write, which changes no record of the pre-state. The
/// branches still race on the counter. Without the counter events, both pairs merge.
pub async fn check_merge_ordered_race(profile: &KindProfile) {
    let discipline = profile.discipline;
    let label = format!("rrs-p9-ordered-{}", discipline.name);
    let mut rig = merge_rig(profile, &label).await;
    let counter = rig.counter(0, SLOT_D);
    let counters = rig.counters();
    let left_body = format!("d!({})", discipline.values[0]);
    let right_body = format!("d!({})", discipline.values[1]);
    let (left, right) = assert_race_row(
        &mut rig,
        (&left_body, &right_body),
        BTreeSet::from([counter.clone()]),
        &counters,
        &merge_take(profile, "d", "take"),
        &format!("{label}-writes"),
    )
    .await;
    for (branch, side) in [(&left, "left"), (&right, "right")] {
        check_branch(
            &rig,
            branch,
            SLOT_D,
            true,
            &format!("{label}-writes-{side}"),
        );
    }
    let own = format!(
        "d!({}) | {}",
        discipline.values[0],
        merge_take(profile, "d", "own")
    );
    let (left, _) = assert_race_row(
        &mut rig,
        (&own, &right_body),
        BTreeSet::from([counter]),
        &counters,
        &format!("d!({})", discipline.values[1]),
        &format!("{label}-own"),
    )
    .await;
    assert_eq!(
        labels(&left),
        expect(&["own"]),
        "{label}-own: the left branch takes its own record"
    );
}

/// Both branches fire the persistent waiter of block 1 on `b`. The fire of an ordered
/// discipline bumps the counter of `b` (decision 31), so the branches race on it. An unordered
/// discipline has no counter, and a persistent waiter stays, so the branches merge, and block 3
/// fires the waiter again.
pub async fn check_merge_persistent_waiter(profile: &KindProfile) {
    let discipline = profile.discipline;
    let label = format!("rrs-p9-persistent-{}", discipline.name);
    let mut rig = merge_rig(profile, &label).await;
    let left_body = format!("b!({})", discipline.values[0]);
    let right_body = format!("b!({})", discipline.values[1]);
    let (left, right) = if discipline.ordered {
        let counters = rig.counters();
        let counter = rig.counter(0, SLOT_B);
        assert_race_row(
            &mut rig,
            (&left_body, &right_body),
            BTreeSet::from([counter]),
            &counters,
            &left_body,
            &label,
        )
        .await
    } else {
        assert_merge_row(
            &mut rig,
            (&left_body, &right_body),
            &left_body,
            &["each", "each", "each"],
            &label,
        )
        .await
    };
    for (branch, side) in [(&left, "left"), (&right, "right")] {
        check_branch(
            &rig,
            branch,
            SLOT_B,
            discipline.ordered,
            &format!("{label}-{side}"),
        );
        assert_eq!(
            labels(branch),
            expect(&["each"]),
            "{label}-{side}: the waiter fires"
        );
    }
}

/// The merge of the log of the program of the family of `profile` with `qualifier` over its
/// pre-state gives its post-state (A4). A program of units runs in sequence, so it also
/// delivers exactly the certain labels of its store part.
pub async fn check_event_coverage(profile: &KindProfile, qualifier: SpaceQualifier) {
    let label = format!("{}:{qualifier}", profile.label());
    let played = native_play(&profile.program(qualifier), profile.limit()).await;
    check_deploy(&played, &label);
    if profile.store.payload == Payload::Unit {
        assert_eq!(
            labels(&played),
            expect(profile.store.part.certain),
            "{label}: the take"
        );
    }
}

/// The merge of two branches over the family of `profile`. The log of its program covers its
/// writes with each qualifier that it plays ([`check_event_coverage`]). On a durable space of
/// values, two writes merge or race as the counter of the discipline says
/// ([`check_merge_unordered_writes`], [`check_merge_ordered_race`]). Two fires of a persistent
/// waiter do the same ([`check_merge_persistent_waiter`]). These rows read the data channel and
/// the counter of a slot, so they run only on a store with the routed layout
/// (`StoreProfile::routed`). A store with a layout of its own pins its merge row in its own
/// suite.
pub async fn check_merge(profile: &KindProfile) {
    for qualifier in played_qualifiers(profile) {
        check_event_coverage(profile, qualifier).await;
    }
    if profile.durable() && profile.store.routed {
        match profile.discipline.ordered {
            true => check_merge_ordered_race(profile).await,
            false => check_merge_unordered_writes(profile).await,
        }
        check_merge_persistent_waiter(profile).await;
    }
}

// ─── The run of a kind ─────────────────────────────────────────────────────────────────────────

/// The kind kit in one line (decision 146, finding F11). It runs the registry check of
/// `profiles`, and each check of this module for each family of `families`. A check runs the
/// parts that the qualifiers, the payload and the layout of a family allow. So the run is valid
/// for each registered family, which `space_kind_kit_runs_over_each_registered_family` shows
/// for the built-in rows. A kind calls it with the rows of
/// `Profiles::built_in` and its own rows ([`Profiles::with`]), and with its registered families.
pub async fn run(profiles: &Profiles, families: &[&'static Family]) {
    check_registry(profiles);
    for family in families {
        let profile = profiles
            .of(family)
            .unwrap_or_else(|| panic!("{family:?}: a family of the kit run has a profile"));
        for qualifier in played_qualifiers(&profile) {
            check_play_replay(&profile, qualifier).await;
        }
        check_qualifiers(&profile).await;
        check_checkpoint_reset(&profile).await;
        check_merge(&profile).await;
        check_cost(&profile).await;
    }
}
