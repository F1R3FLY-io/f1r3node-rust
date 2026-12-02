//! Added by the ca-canary merge of 2026-11-25 (DR-140 items 3 and 4; step 6): the signed
//! phloLimit of a native run (F:365, Decision 51). A run's configuration carries the signed
//! phloLimit of its deployment, and the close's owner-only configuration carries none. The reset
//! of a run sets the limit of its budget, and the run fills its undeclared seals and opens its
//! implicit seals with it. Added by the ca-canary merge of 2026-11-25 (DR-140 item 3; step 6, part
//! 2 item 12): native replay fills the seals of the term that it evaluates as play does, so play
//! and replay store the same seals.

use std::collections::{BTreeSet, HashMap};

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use models::rhoapi::{CostRegion, CostSignature, ListParWithRandom, Par};
use models::rust::phlo_schedule::PhloGenesisPolicy;
use models::rust::utils::new_gstring_par;
use rspace_plus_plus::rspace::rspace::RSpace;
use rspace_plus_plus::rspace::rspace_interface::ISpace;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;

use super::tests::{config, journal_limits, native_schedule, with_priced_contract};
use super::*;
use crate::rust::interpreter::accounting::authority::sig_to_cost_signature;
use crate::rust::interpreter::accounting::costs::Cost;
use crate::rust::interpreter::accounting::owner_funding::OwnerTable;
use crate::rust::interpreter::accounting::rev_stack::{RevAmount, RevStackError, WalletOwner};
use crate::rust::interpreter::accounting::Sig;
use crate::rust::interpreter::compiler::normalizer::cost_accounting::sig::canon_ground;
use crate::rust::interpreter::external_services::ExternalServices;
use crate::rust::interpreter::interpreter::InterpreterImpl;
use crate::rust::interpreter::matcher::r#match::Matcher;
use crate::rust::interpreter::merging::mergeable_tags::default_mergeable_tags;
use crate::rust::interpreter::rho_runtime::{
    create_native_replay_env, create_rho_env, NativeReplayEnvironment, RhoRuntime, RhoRuntimeImpl,
};
use crate::rust::interpreter::test_utils::resources::create_runtimes;

const SIGNED_LIMIT: u64 = 1_000_000;

const DECLARED_LIMIT: u64 = 5;

struct NoHold;

impl CloseHolds for NoHold {
    fn hold(&self, _: &WalletOwner) -> Result<RevAmount, RevStackError> { Ok(RevAmount::ZERO) }
}

fn no_purse(_: &CostSignature) -> Option<OwnerPurseSet> { None }

fn owner_only_config() -> NativeRuntimeConfig {
    let descriptor = native_schedule([1; 4], 0);
    let schedule = PhloScheduleBinding::new(&descriptor, PhloGenesisPolicy::LIMITS)
        .expect("a schedule binding");
    NativeRuntimeConfig::owner_only(
        &schedule,
        NativeBudgetTraceLimits {
            attempts: 100_000,
            path_segments: 4096,
            regions: NativePhloRegionLimits {
                regions: 1000,
                encoded_authority_bytes: 10_000_000,
            },
        },
        Arc::new(OwnerFundingBinding::new(
            BTreeSet::new(),
            no_purse,
            OwnerTable::empty(0),
        )),
        Arc::new(NoHold),
    )
    .expect("an owner-only configuration")
}

fn idle_budget() -> RuntimeBudget { RuntimeBudget::new(Cost::create(1, "firing limit test")) }

fn channel(name: &str) -> Par { new_gstring_par(name.to_string(), Vec::new(), false) }

fn named(name: &str) -> CostSignature {
    sig_to_cost_signature(&Sig::Ground(canon_ground(name))).expect("a ground signature")
}

async fn datum_regions(runtime: &RhoRuntimeImpl, name: &str) -> Vec<CostRegion> {
    let data = runtime.get_data(&channel(name)).await;
    assert_eq!(data.len(), 1, "one datum stays on {name}");
    data[0]
        .a
        .cost_authority
        .clone()
        .expect("the stored datum has a seal")
        .regions
}

fn limits_of(regions: &[CostRegion], signature: &CostSignature) -> Vec<Option<u64>> {
    regions
        .iter()
        .filter(|region| region.signature.as_ref() == Some(signature))
        .map(|region| region.firing_limit)
        .collect()
}

#[test]
fn a_run_carries_the_signed_phlo_limit_of_its_deployment() {
    let budget = idle_budget();
    assert_eq!(budget.signed_firing_limit(), None);
    budget
        .reset_for_native_execution(config(SIGNED_LIMIT, [1; 4]))
        .expect("an idle metered budget");
    assert_eq!(budget.signed_firing_limit(), Some(SIGNED_LIMIT));
}

#[test]
fn a_later_run_replaces_the_signed_phlo_limit_of_an_earlier_run() {
    let budget = idle_budget();
    budget
        .reset_for_native_execution(config(SIGNED_LIMIT, [1; 4]))
        .expect("an idle metered budget");
    budget
        .reset_for_native_execution(config(DECLARED_LIMIT, [1; 4]))
        .expect("an idle metered budget");
    assert_eq!(budget.signed_firing_limit(), Some(DECLARED_LIMIT));
}

#[test]
fn the_close_carries_no_signed_phlo_limit() {
    let budget = idle_budget();
    budget
        .reset_for_native_execution(config(SIGNED_LIMIT, [1; 4]))
        .expect("an idle metered budget");
    budget
        .reset_for_native_execution(owner_only_config())
        .expect("an idle metered budget");
    assert_eq!(budget.signed_firing_limit(), None);
}

#[test]
fn a_token_reset_clears_the_signed_phlo_limit() {
    let budget = idle_budget();
    budget
        .reset_for_native_execution(config(SIGNED_LIMIT, [1; 4]))
        .expect("an idle metered budget");
    budget.reset_from_token(&Token::coalesced(budget.signature(), 0));
    assert_eq!(budget.signed_firing_limit(), None);
}

#[tokio::test]
async fn a_run_fills_its_seals_with_the_signed_phlo_limit() {
    let mut manager = InMemoryStoreManager::new();
    let stores = manager.r_space_stores().await.expect("in-memory stores");
    let (mut runtime, _, _) = create_runtimes(stores, false, &mut Vec::new()).await;
    runtime.cost.set_deploy_signature_funded(
        b"firing-limit-run",
        Sig::And(
            Box::new(Sig::Ground(vec![9])),
            Box::new(Sig::Ground(canon_ground("w"))),
        ),
    );
    let evaluation = runtime
        .evaluate_with_native_phlo(
            r#"@"firing-limit-implicit"!(0) |
               {% @"firing-limit-undeclared"!(0) %}[ w ] |
               {% @"firing-limit-declared"!(0) %}[ w ; 5 ]"#,
            HashMap::new(),
            Blake2b512Random::create_from_bytes(b"firing-limit-run"),
            None,
            config(SIGNED_LIMIT, [1; 4]),
        )
        .await
        .expect("the native evaluation runs");
    assert!(evaluation.errors.is_empty(), "{:?}", evaluation.errors);
    let implicit = datum_regions(&runtime, "firing-limit-implicit").await;
    assert!(!implicit.is_empty(), "the implicit seal has a region");
    assert!(
        implicit
            .iter()
            .all(|region| region.firing_limit == Some(SIGNED_LIMIT)),
        "{implicit:?}"
    );
    assert_eq!(
        limits_of(
            &datum_regions(&runtime, "firing-limit-undeclared").await,
            &named("w")
        ),
        vec![Some(SIGNED_LIMIT)]
    );
    assert_eq!(
        limits_of(
            &datum_regions(&runtime, "firing-limit-declared").await,
            &named("w")
        ),
        vec![Some(DECLARED_LIMIT)]
    );
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 3; step 6, part 2 item 12): a
/// deployment with an implicit seal, a seal that declares no limit, and a seal that declares one.
const SEALED_TERM: &str = r#"@"firing-limit-implicit"!(0) |
    {% @"firing-limit-undeclared"!(0) %}[ w ] |
    {% @"firing-limit-declared"!(0) %}[ w ; 5 ]"#;

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 3; step 6, part 2 item 12): the
/// channels of the sealed datums of `SEALED_TERM`.
const SEALED_CHANNELS: [&str; 3] = [
    "firing-limit-implicit",
    "firing-limit-undeclared",
    "firing-limit-declared",
];

const SEALED_SEED: &[u8] = b"firing-limit-replay";

fn sealed_signature() -> Sig {
    Sig::And(
        Box::new(Sig::Ground(vec![9])),
        Box::new(Sig::Ground(canon_ground("w"))),
    )
}

/// A budget of the deployment of `SEALED_TERM`, idle, as play takes it.
fn sealed_budget() -> RuntimeBudget {
    let budget = RuntimeBudget::new(Cost::unsafe_max());
    budget.set_deploy_signature_funded(SEALED_SEED, sealed_signature());
    budget
}

/// The trace of a play of `SEALED_TERM` from an empty pre-state, with play's stored datums.
struct SealedPlay {
    history: Arc<
        Box<
            dyn rspace_plus_plus::rspace::history::history_repository::HistoryRepository<
                    Par,
                    models::rhoapi::BindPattern,
                    ListParWithRandom,
                    models::rhoapi::TaggedContinuation,
                > + Send
                + Sync,
        >,
    >,
    trace: CheckedNativeOperationTrace,
    stored: Vec<ListParWithRandom>,
}

/// Plays `SEALED_TERM` as casper plays a deployment: `inj_attempt_with_native_phlo` parses the
/// term and fills its seals with the signed phloLimit before it evaluates it.
async fn play_sealed() -> SealedPlay {
    let mut stores = InMemoryStoreManager::new();
    let (space, _) = RSpace::create_with_replay(
        stores.r_space_stores().await.expect("in-memory stores"),
        Arc::new(Box::new(Matcher)),
    )
    .expect("a play space");
    space.create_checkpoint().await.expect("the pre-state");
    let history = space.get_history_repository();
    let budget = sealed_budget();
    let merge_chs = Arc::new(tokio::sync::RwLock::new(HashMap::new()));
    let (reducer, _, _, _) = create_rho_env(
        space.clone(),
        Arc::clone(&merge_chs),
        Arc::new(default_mergeable_tags()),
        &mut Vec::new(),
        budget.clone(),
        ExternalServices::noop(),
        crate::rust::interpreter::io::handle_table::FileHandleTable::new(),
    )
    .await
    .expect("a play environment");
    let evaluation = InterpreterImpl::new(budget, merge_chs)
        .inj_attempt_with_native_phlo(
            &reducer,
            SEALED_TERM,
            HashMap::new(),
            Blake2b512Random::create_from_bytes(SEALED_SEED),
            None,
            config(SIGNED_LIMIT, [1; 4]),
        )
        .await
        .expect("the native play runs");
    assert!(evaluation.errors.is_empty(), "{:?}", evaluation.errors);
    let recording = evaluation
        .native_budget_recording
        .expect("a native play records its budget");
    let operations = evaluation
        .native_operation_recording
        .expect("a native play records its operations");
    let store = space.get_store();
    let mut stored = Vec::with_capacity(SEALED_CHANNELS.len());
    for name in SEALED_CHANNELS {
        let data = store.get_data(&channel(name));
        assert_eq!(data.len(), 1, "play stores one datum on {name}");
        stored.push(data[0].a.clone());
    }
    let log = space.create_soft_checkpoint().await.log;
    let trace = with_priced_contract(SIGNED_LIMIT, [1; 4], 0, |contract| {
        contract
            .check_operation_journal(recording.session, &recording, operations, journal_limits())
            .expect("a checked journal")
    })
    .bind_trace(log.into(), NativeOperationTraceLimits {
        events: 10_000,
        source_entries: 100_000,
        source_bytes: 100_000_000,
        telemetry_items: 10_000,
        telemetry_bytes: 10_000_000,
    })
    .expect("a bound trace");
    SealedPlay {
        history,
        trace,
        stored,
    }
}

/// A native replay environment for `played`, with the budget that casper's replay resets with the
/// run's configuration (v6/meter.rs).
async fn replay_environment(
    played: SealedPlay,
) -> (NativeReplayEnvironment, Vec<ListParWithRandom>) {
    let budget = sealed_budget();
    budget
        .reset_for_native_execution(config(SIGNED_LIMIT, [1; 4]))
        .expect("an idle metered budget");
    let environment = create_native_replay_env(
        played.trace,
        played.history,
        Arc::new(Box::new(Matcher)),
        Arc::new(tokio::sync::RwLock::new(HashMap::new())),
        Arc::new(default_mergeable_tags()),
        &mut Vec::new(),
        budget,
        ExternalServices::noop(),
    )
    .await
    .expect("a replay environment");
    (environment, played.stored)
}

/// The stored datum of each sealed channel in the replay's session.
async fn replay_stored(environment: &NativeReplayEnvironment) -> Option<Vec<ListParWithRandom>> {
    let mut stored = Vec::with_capacity(SEALED_CHANNELS.len());
    for name in SEALED_CHANNELS {
        let mut data = environment.get_data(&channel(name)).await.ok()?;
        match (data.pop(), data.is_empty()) {
            (Some(datum), true) => stored.push(datum.a),
            _ => return None,
        }
    }
    Some(stored)
}

fn regions_of(datum: &ListParWithRandom) -> &[CostRegion] {
    &datum
        .cost_authority
        .as_ref()
        .expect("the stored datum has a seal")
        .regions
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 3; step 6, part 2 item 12; F:365, M7
/// `LimitFromWriterOnly`): casper replays a deployment by evaluating its parsed term, which no one
/// filled, in a native replay environment whose budget carries the signed phloLimit. The replay
/// fills the term as play does, so play and replay store the same seals: the seal that declares no
/// limit holds the signed phloLimit, the declared limit stays as declared, and the implicit seal
/// holds the signed phloLimit. Control: the same replay of the unfilled term without the fill
/// (`evaluate_raw`) does not replay as played.
#[tokio::test]
async fn play_and_replay_store_the_same_filled_seals() {
    let (mut environment, played) = replay_environment(play_sealed().await).await;
    let parsed =
        InterpreterImpl::parse_source(SEALED_TERM, HashMap::new()).expect("casper parses the term");
    let evaluation = environment
        .evaluate(parsed, Blake2b512Random::create_from_bytes(SEALED_SEED))
        .await
        .expect("the replay matches play");
    assert!(evaluation.errors.is_empty(), "{:?}", evaluation.errors);
    let replayed = replay_stored(&environment)
        .await
        .expect("the replay stores one datum on each sealed channel");
    assert_eq!(replayed, played, "play and replay store the same seals");
    let [implicit, undeclared, declared] = [0, 1, 2].map(|index| regions_of(&replayed[index]));
    assert!(!implicit.is_empty(), "the implicit seal has a region");
    assert!(
        implicit
            .iter()
            .all(|region| region.firing_limit == Some(SIGNED_LIMIT)),
        "{implicit:?}"
    );
    assert_eq!(limits_of(undeclared, &named("w")), vec![Some(SIGNED_LIMIT)]);
    assert_eq!(limits_of(declared, &named("w")), vec![Some(DECLARED_LIMIT)]);

    let (mut unfilled, played) = replay_environment(play_sealed().await).await;
    let (result, _) = unfilled
        .evaluate_raw(
            InterpreterImpl::parse_source(SEALED_TERM, HashMap::new())
                .expect("casper parses the term"),
            Blake2b512Random::create_from_bytes(SEALED_SEED),
        )
        .await;
    let complete = unfilled.check_complete().await;
    let stored = replay_stored(&unfilled).await;
    assert!(
        !(result.is_ok() && complete.is_ok() && stored.as_ref() == Some(&played)),
        "a replay of the unfilled term differs from play: {result:?} {complete:?}"
    );
}
