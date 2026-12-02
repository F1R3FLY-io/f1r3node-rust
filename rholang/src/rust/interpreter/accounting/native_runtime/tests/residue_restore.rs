//! Added by the ca-canary merge of 2026-11-28 (R-1): a peek restores the datum that it read
//! (reduce.rs `produce_peeks`), and the restoration registers the introduction authority that
//! `seal_introduction_authority` resolves from the stored seal of the datum. A send stores a seal
//! that resolves to its introduction authority, so the restoration of a datum that the same run
//! sent registers the authority of the send again (reduce.rs, `seal_introduction_authority`).
//!
//! A system body opens the region of the running deployment with the signed phloLimit of the
//! deployment (DR-140 item 4; F:365) and stores the residue of that region (DR-101). The
//! restoration must resolve the residue to that region, firing limit included, or the
//! introduction registry refuses the second registration (accounting/mod.rs
//! `register_introduction`) with `AuthorityError::EventIdentityConflict`.

use std::collections::HashMap;
use std::sync::Arc;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use models::rhoapi::{CostAuthority, CostSignature, ListParWithRandom, Par};
use models::rust::utils::new_gstring_par;
use rspace_plus_plus::rspace::internal::Datum;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
use rspace_plus_plus::rspace::trace::event::Produce;
use tokio::sync::RwLock;

use super::*;
use crate::rust::interpreter::accounting::authority::{
    is_unit_cost_signature, system_residue_authority, AuthorityByteEventKind, AuthorityError,
};
use crate::rust::interpreter::accounting::byte_accounting::produce_introduction_identity;
use crate::rust::interpreter::accounting::byte_receipts::ByteObservation;
use crate::rust::interpreter::accounting::costs::Cost;
use crate::rust::interpreter::accounting::firing::fill_firing_limits;
use crate::rust::interpreter::accounting::native_phlo_rules::NativeAttemptStage;
use crate::rust::interpreter::accounting::owner_funding::{
    OwnerFundingBinding, OwnerPurseSet, OwnerTable,
};
use crate::rust::interpreter::accounting::Sig;
use crate::rust::interpreter::compiler::compiler::Compiler;
use crate::rust::interpreter::compiler::normalizer::cost_accounting::sig::canon_ground;
use crate::rust::interpreter::errors::InterpreterError;
use crate::rust::interpreter::external_services::ExternalServices;
use crate::rust::interpreter::matcher::r#match::Matcher;
use crate::rust::interpreter::merging::mergeable_tags::default_mergeable_tags;
use crate::rust::interpreter::rho_runtime::{create_native_replay_env, RhoRuntime, RhoRuntimeImpl};
use crate::rust::interpreter::test_utils::resources::create_runtimes;

/// The signed phloLimit of the firing runs.
const SIGNED_LIMIT: u64 = 1_000_000;

/// The price of the firing runs.
const PRICE: u64 = 1;

/// A contract whose body sends a datum on a fresh name and peeks it. The peek restores a datum
/// that the body sent in the same run.
const PEEKING_CONTRACT: &str =
    r#"contract @"r1-peek"(ret) = { new cell in { cell!(7) | for (@v <<- cell) { ret!(v) } } }"#;

/// The same contract with a linear receive. Nothing is restored.
const RECEIVING_CONTRACT: &str =
    r#"contract @"r1-receive"(ret) = { new cell in { cell!(7) | for (@v <- cell) { ret!(v) } } }"#;

/// A run that calls the contract on `channel` and waits for its reply.
fn calling_term(channel: &str) -> String {
    format!(
        r#"new ret in {{ @"{channel}"!(*ret) | for (@v <- ret) {{ @"{channel}-reply"!(v) }} }}"#
    )
}

fn caller() -> Sig { Sig::Ground(canon_ground("r1-caller")) }

fn storer() -> Sig { Sig::Ground(canon_ground("r1-storer")) }

async fn fresh_runtime() -> RhoRuntimeImpl {
    let mut manager = InMemoryStoreManager::new();
    let stores = manager.r_space_stores().await.expect("in-memory stores");
    let (runtime, _, _) = create_runtimes(stores, false, &mut Vec::new()).await;
    runtime
}

/// Evaluates `term` as system work, as genesis does: without a native configuration and for the
/// Unit signature. Its stored processes carry system seals (DR-101), so their bodies are system
/// bodies.
async fn evaluate_as_system(runtime: &mut RhoRuntimeImpl, deploy: &[u8], term: &str) {
    runtime.cost.set_deploy_signature_funded(deploy, Sig::Unit);
    let evaluation = runtime
        .evaluate(
            term,
            Cost::unsafe_max(),
            HashMap::new(),
            Blake2b512Random::create_from_bytes(deploy),
        )
        .await
        .expect("the system evaluation runs");
    assert!(evaluation.errors.is_empty(), "{:?}", evaluation.errors);
}

/// The errors of `term` played natively for `signer` with the signed phloLimit `SIGNED_LIMIT`.
async fn native_errors(
    runtime: &mut RhoRuntimeImpl,
    deploy: &[u8],
    signer: Sig,
    term: &str,
) -> Vec<InterpreterError> {
    runtime.cost.set_deploy_signature_funded(deploy, signer);
    runtime
        .evaluate_with_native_phlo(
            term,
            HashMap::new(),
            Blake2b512Random::create_from_bytes(deploy),
            None,
            priced_config(SIGNED_LIMIT, [1; 4], PRICE),
        )
        .await
        .expect("the native evaluation runs")
        .errors
}

fn conflicts(errors: &[InterpreterError]) -> usize {
    let conflict = AuthorityError::EventIdentityConflict.to_string();
    errors
        .iter()
        .filter(
            |error| matches!(error, InterpreterError::ReduceError(message) if *message == conflict),
        )
        .count()
}

/// The reply that the calling run stored on `channel-reply`.
async fn reply(runtime: &RhoRuntimeImpl, channel: &str) -> usize {
    runtime
        .get_data(&models::rust::utils::new_gstring_par(
            format!("{channel}-reply"),
            Vec::new(),
            false,
        ))
        .await
        .len()
}

#[tokio::test]
async fn a_peek_in_a_system_body_restores_a_datum_of_its_run_without_a_conflict() {
    let mut runtime = fresh_runtime().await;
    evaluate_as_system(&mut runtime, b"r1-peek-store", PEEKING_CONTRACT).await;
    let errors = native_errors(
        &mut runtime,
        b"r1-peek-fire",
        caller(),
        &calling_term("r1-peek"),
    )
    .await;
    assert_eq!(conflicts(&errors), 0, "{errors:?}");
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(reply(&runtime, "r1-peek").await, 1);
}

/// Negative control: without a peek nothing is restored, so the registry sees one registration
/// of each introduction.
#[tokio::test]
async fn a_receive_in_a_system_body_restores_nothing_and_has_no_conflict() {
    let mut runtime = fresh_runtime().await;
    evaluate_as_system(&mut runtime, b"r1-receive-store", RECEIVING_CONTRACT).await;
    let errors = native_errors(
        &mut runtime,
        b"r1-receive-fire",
        caller(),
        &calling_term("r1-receive"),
    )
    .await;
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(reply(&runtime, "r1-receive").await, 1);
}

/// Negative control: a body that a deployment stored is not a system body. Its send stores the
/// region that it registers, which resolves to itself, so the restoration registers the same
/// authority.
#[tokio::test]
async fn a_peek_in_a_stored_deployment_body_restores_without_a_conflict() {
    let mut runtime = fresh_runtime().await;
    let stored = native_errors(&mut runtime, b"r1-user-store", storer(), PEEKING_CONTRACT).await;
    assert!(stored.is_empty(), "{stored:?}");
    let errors = native_errors(
        &mut runtime,
        b"r1-user-fire",
        caller(),
        &calling_term("r1-peek"),
    )
    .await;
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(reply(&runtime, "r1-peek").await, 1);
}

/// Added by the ca-canary merge of 2026-11-28 (R-1): the replay of a run whose system body peeks a
/// datum of the run agrees with play: the same errors, the same phlo, the same byte observations,
/// and the replay data checks. Play and replay register the same authorities in the order of the
/// play log, so the conflict of R-1 was a failed run in both, not a difference between them.
#[tokio::test]
async fn the_replay_of_a_peek_in_a_system_body_agrees_with_play() {
    let mut manager = InMemoryStoreManager::new();
    let stores = manager.r_space_stores().await.expect("in-memory stores");
    let (mut play, mut replay, _) = create_runtimes(stores, false, &mut Vec::new()).await;
    evaluate_as_system(&mut play, b"r1-replay-store", PEEKING_CONTRACT).await;
    let root = play.create_checkpoint().await.root;
    let term = calling_term("r1-peek");
    let rand = Blake2b512Random::create_from_bytes(b"r1-replay-fire");
    for runtime in [&play, &replay] {
        runtime
            .cost
            .set_deploy_signature_funded(b"r1-replay-fire", caller());
    }
    let played = play
        .evaluate_with_native_phlo(
            &term,
            HashMap::new(),
            rand.clone(),
            None,
            priced_config(SIGNED_LIMIT, [1; 4], PRICE),
        )
        .await
        .expect("play runs");
    let checkpoint = play.create_checkpoint().await;
    replay
        .reset(&root)
        .await
        .expect("replay resets to the stored contract");
    replay
        .rig(checkpoint.log)
        .await
        .expect("replay rigs the log of play");
    let replayed = replay
        .evaluate_with_native_phlo(
            &term,
            HashMap::new(),
            rand,
            None,
            priced_config(SIGNED_LIMIT, [1; 4], PRICE),
        )
        .await
        .expect("replay runs");
    let checked = replay.check_replay_data().await;
    assert_eq!(
        format!("{:?}", played.errors),
        format!("{:?}", replayed.errors)
    );
    assert_eq!(played.native_phlo_usage, replayed.native_phlo_usage);
    assert_eq!(played.byte_observations, replayed.byte_observations);
    assert!(checked.is_ok(), "{checked:?}");
    assert_eq!(conflicts(&played.errors), 0, "{:?}", played.errors);
    assert!(played.errors.is_empty(), "{:?}", played.errors);
    assert_eq!(reply(&play, "r1-peek").await, 1);
}

// ---- Added by the ca-canary merge of 2026-11-28 (R-1, part 2, step 2): the other residue
// contexts. A COMM resolves the payer region of a stored residue (rho_runtime.rs `observe_comm`,
// or the owner handle's residue of operations.rs `start_native_owner_operation`), the owner path
// resolves the restoration of a peek (owner_funding.rs `restoration_observations`), and replay
// does both again (replay_authority.rs `residue_context`, replay/owners.rs `bind`). These
// resolutions carry no firing limit. The readers of a region's firing limit read stored seals
// only. The tests fail if such a resolved region reaches a reader: if the stored seal of the datum
// is not the residue that its send wrote, if region terms or event authorities conflict, or if
// replay differs from play.

/// A system contract whose body sends one datum on the caller's name and one on a public name.
const GIVING_CONTRACT: &str = r#"contract @"r1-give"(ret) = { ret!(7) | @"r1-give-kept"!(8) }"#;

/// A run that joins the first datum of the giving contract with a datum of its own, and then
/// peeks the second datum, which the system body sent in this run.
const TAKING_TERM: &str = r#"new ret, mine in {
  @"r1-give"!(*ret) | mine!(9) |
  for (@a <- ret & @b <- mine) {
    for (@c <<- @"r1-give-kept") { @"r1-give-reply"!(a + b + c) }
  }
}"#;

const TRACE_LIMITS: NativeOperationTraceLimits = NativeOperationTraceLimits {
    events: 1_000_000,
    source_entries: 1_000_000,
    source_bytes: 1 << 30,
    telemetry_items: 1_000_000,
    telemetry_bytes: 1 << 30,
};

fn public(name: &str) -> Par { new_gstring_par(name.to_string(), Vec::new(), false) }

fn no_purse(_: &CostSignature) -> Option<OwnerPurseSet> { None }

/// A binding whose only client lane is the lane of the caller. It lists no owner.
fn caller_binding() -> Arc<OwnerFundingBinding> {
    Arc::new(OwnerFundingBinding::new(
        [caller()].iter().map(Sig::lane_hash).collect(),
        no_purse,
        OwnerTable::empty(0),
    ))
}

fn taking_config(binding: Option<&Arc<OwnerFundingBinding>>) -> NativeRuntimeConfig {
    let config = priced_config(SIGNED_LIMIT, [1; 4], PRICE);
    match binding {
        Some(binding) => config.with_owner_funding(Arc::clone(binding)),
        None => config,
    }
}

fn one_datum(data: Vec<Datum<ListParWithRandom>>, name: &str) -> ListParWithRandom {
    assert_eq!(data.len(), 1, "one datum on {name}");
    data.into_iter().next().expect("one datum").a
}

/// The datum that the system body sent on "r1-give-kept" in the taking run, and its stored seal.
struct KeptDatum {
    identity: [u8; 32],
    introduction: CostAuthority,
    stored: CostAuthority,
}

/// The rows of a taking run register the authority of the send twice (the send and the
/// restoration of the peek), with the signed limit; the stored seal is the residue of that
/// authority; and a COMM row holds the resolved payer region.
fn check_taking_run(
    rows: &[Arc<ByteObservation>],
    kept: &ListParWithRandom,
    deploy_id: &[u8; 32],
) -> KeptDatum {
    let identity =
        produce_introduction_identity(&Produce::create(&public("r1-give-kept"), kept, false));
    let introductions: Vec<&Arc<ByteObservation>> = rows
        .iter()
        .filter(|row| {
            row.event_id == identity && row.kind == AuthorityByteEventKind::ProduceIntroduction
        })
        .collect();
    assert_eq!(introductions.len(), 2, "{introductions:?}");
    assert_eq!(introductions[0].authority, introductions[1].authority);
    let introduction = introductions[0].authority.clone();
    assert_eq!(introduction.regions.len(), 1, "{introduction:?}");
    let region = &introduction.regions[0];
    let signature = region.signature.as_ref().expect("a signed region");
    assert!(!is_unit_cost_signature(signature), "{introduction:?}");
    assert_eq!(region.firing_limit, Some(SIGNED_LIMIT));
    let stored = kept
        .cost_authority
        .clone()
        .expect("the kept datum has a seal");
    assert_eq!(
        stored,
        system_residue_authority(&introduction, deploy_id).expect("the residue of the send")
    );
    assert!(stored.regions.iter().all(|region| {
        region
            .signature
            .as_ref()
            .is_some_and(is_unit_cost_signature)
    }));
    assert!(
        rows.iter().any(|row| {
            row.kind == AuthorityByteEventKind::Comm
                && row.authority.regions.iter().any(|resolved| {
                    resolved.instance_id == region.instance_id
                        && resolved.signature == region.signature
                })
        }),
        "no COMM row holds the resolved payer region"
    );
    KeptDatum {
        identity,
        introduction,
        stored,
    }
}

/// With a binding, the COMM of the peek records the restoration with the resolved payer region,
/// and both introductions of the kept datum (the send and the restoration) are granted.
fn check_owner_restoration(recording: &NativeBudgetRecording, kept: &KeptDatum) {
    let region = &kept.introduction.regions[0];
    let restorations: Vec<&Arc<ByteObservation>> = recording
        .attempts
        .iter()
        .filter(|attempt| attempt.occurrence.stage == NativeAttemptStage::Comm)
        .flat_map(|attempt| attempt.restorations.iter())
        .filter(|restoration| restoration.event_id == kept.identity)
        .collect();
    assert_eq!(restorations.len(), 1, "{restorations:?}");
    assert!(restorations[0].authority.regions.iter().any(|resolved| {
        resolved.instance_id == region.instance_id && resolved.signature == region.signature
    }));
    let introductions: Vec<bool> = recording
        .attempts
        .iter()
        .filter(|attempt| {
            attempt.occurrence.stage == NativeAttemptStage::ProduceIntroduction
                && attempt.observation.event_id == kept.identity
        })
        .map(|attempt| attempt.granted)
        .collect();
    assert_eq!(introductions, vec![true, true]);
}

/// Stores the giving contract as system work, plays the taking run natively with `binding`,
/// checks play, and replays the run through the native replay session with its journal.
async fn taking_round(binding: Option<Arc<OwnerFundingBinding>>) {
    let deploy: &[u8] = b"r1-give-take";
    let mut manager = InMemoryStoreManager::new();
    let stores = manager.r_space_stores().await.expect("in-memory stores");
    let (mut play, _, history) = create_runtimes(stores, false, &mut Vec::new()).await;
    evaluate_as_system(&mut play, b"r1-give-store", GIVING_CONTRACT).await;
    let pre_state = play.create_checkpoint().await.root;
    play.cost.set_deploy_signature_funded(deploy, caller());
    let deploy_id = play.cost.deploy_id();
    let rand = Blake2b512Random::create_from_bytes(deploy);
    let played = play
        .evaluate_with_native_phlo(
            TAKING_TERM,
            HashMap::new(),
            rand.clone(),
            None,
            taking_config(binding.as_ref()),
        )
        .await
        .expect("the taking run plays");
    assert!(played.errors.is_empty(), "{:?}", played.errors);
    let log = play.create_checkpoint().await.log;
    assert_eq!(reply(&play, "r1-give").await, 1);
    let kept = one_datum(play.get_data(&public("r1-give-kept")).await, "r1-give-kept");
    let kept = check_taking_run(&played.byte_observations.rows, &kept, &deploy_id);
    let recording = played
        .native_budget_recording
        .clone()
        .expect("a native run records");
    if binding.is_some() {
        check_owner_restoration(&recording, &kept);
    }
    let operations = played
        .native_operation_recording
        .clone()
        .expect("a native run journals");
    let trace = with_priced_contract(SIGNED_LIMIT, [1; 4], PRICE, |contract| {
        contract.check_operation_journal_with_owners(
            recording.session,
            &recording,
            operations,
            journal_limits(),
            binding.as_deref(),
        )
    })
    .expect("the journal of the taking run checks")
    .bind_trace(log.into(), TRACE_LIMITS)
    .expect("the trace of the taking run binds");
    let budget = RuntimeBudget::new(Cost::unsafe_max());
    budget.set_deploy_signature_funded(deploy, caller());
    budget
        .reset_for_native_execution(taking_config(binding.as_ref()))
        .expect("the replay budget resets");
    let history = history
        .reset(&pre_state)
        .expect("the history resets to the pre-state of the taking run");
    let mut environment = create_native_replay_env(
        trace,
        Arc::new(history),
        Arc::new(Box::new(Matcher)),
        Arc::new(RwLock::new(HashMap::new())),
        Arc::new(default_mergeable_tags()),
        &mut Vec::new(),
        budget,
        ExternalServices::noop(),
    )
    .await
    .expect("the replay environment starts");
    let mut term = Compiler::source_to_adt(TAKING_TERM).expect("the taking term parses");
    fill_firing_limits(&mut term, SIGNED_LIMIT);
    let replayed = environment
        .evaluate(term, rand)
        .await
        .expect("the taking run replays");
    environment
        .check_complete()
        .await
        .expect("the replay completes every recorded operation");
    assert_eq!(
        format!("{:?}", played.errors),
        format!("{:?}", replayed.errors)
    );
    assert_eq!(played.native_phlo_usage, replayed.native_phlo_usage);
    assert_eq!(played.byte_observations, replayed.byte_observations);
    let replayed_kept = one_datum(
        environment
            .get_data(&public("r1-give-kept"))
            .await
            .expect("the replay reads the kept datum"),
        "r1-give-kept",
    );
    assert_eq!(replayed_kept.cost_authority.as_ref(), Some(&kept.stored));
}

/// Without owner funding: the play COMMs (rho_runtime.rs `observe_comm`) and their replay
/// (replay_authority.rs `residue_context`).
#[tokio::test]
async fn resolved_payer_regions_of_comms_reach_no_firing_limit_reader() {
    taking_round(None).await;
}

/// With owner funding: the owner handle's COMMs, item tests and restorations (operations.rs
/// `start_native_owner_operation`) and their replay (replay/owners.rs `bind`).
#[tokio::test]
async fn resolved_payer_regions_of_owner_comms_reach_no_firing_limit_reader() {
    taking_round(Some(caller_binding())).await;
}
