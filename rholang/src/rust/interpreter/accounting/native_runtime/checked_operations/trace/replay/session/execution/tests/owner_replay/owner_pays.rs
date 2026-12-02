//! Added by the ca-canary merge of 2026-11-28 (R1D part 4, O-9 and R-14): who pays for a stored
//! process, in play and in native replay. A client (`firer`) fires a continuation that `storer`
//! stored, with owner funding that lists `owner`. The owner pays the body of its sealed process
//! (F:362), a firing exists only when each run's share of its wallet holds its bound (F:365,
//! F:367, F:368), the client pays a body that it wrote, and the writer of an unsealed stored
//! contract pays its body (F:264, D75).
// Added by the ca-canary merge of 2026-11-28 (B2; R1D part 4, o9-b2-acceptance.patch): the next
// paragraph of the module documentation.
//!
//! The R-14 form, the covered control and the O-9 forms whose firing the share holds need the
//! scope charge of rev2 Points 1-3: the recorder flags each attempt of a firing, the fold steps
//! the firing, and replay checks the flag and follows the verdict of the fold (F:369, F:371-374).

use num_bigint::BigInt;

use super::*;
// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, decision 9): identity
// (i) of the held regions.
use crate::rust::interpreter::accounting::authority::has_origin_identity;
use crate::rust::interpreter::accounting::authority::is_unit_cost_signature;
// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution): the COMM rows of the
// shapes, their region prices and their data-only masks.
use crate::rust::interpreter::accounting::authority::{
    rekeyed_key, stored_price, AuthorityByteEventKind,
};
use crate::rust::interpreter::accounting::byte_receipts::{data_only_bit, ByteObservation};
// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, decision 9): the deploy
// id of a run.
use crate::rust::interpreter::accounting::envelope_sig_single;
use crate::rust::interpreter::accounting::native_phlo_rules::NativePhloRegionLimits;
use crate::rust::interpreter::accounting::native_runtime::NativeFiringUsage;

// Added by the ca-canary merge of 2026-11-28 (B2; R1D part 4, o9-b2-acceptance.patch): the R-14
// form.
const R14_STORE: &str =
    r#"{% contract @"r14-svc"(_) = { @"r14-out"!(1) | @"r14-out"!(2) } %}[ owner ; 1 ]"#;
const R14_RUN: &str = r#"@"r14-svc"!(0)"#;
const R14_NAMES: [&str; 2] = ["r14-svc", "r14-out"];

/// Bodies of 0, 1 and 2 sends under a bound that covers them.
const BODY_STORES: [&str; 3] = [
    r#"{% contract @"body-svc"(_) = { Nil } %}[ owner ; 100000 ]"#,
    r#"{% contract @"body-svc"(_) = { @"body-out"!(1) } %}[ owner ; 100000 ]"#,
    r#"{% contract @"body-svc"(_) = { @"body-out"!(1) | @"body-out"!(2) } %}[ owner ; 100000 ]"#,
];
const BODY_RUN: &str = r#"@"body-svc"!(0)"#;
const BODY_NAMES: [&str; 2] = ["body-svc", "body-out"];

const O9_LOOP: &str = "new loop in { contract loop(@n) = { loop!(n + 1) } | loop!(0) }";
const O9_RUN: &str = r#"@"o9-svc"!(0)"#;
const O9_NAMES: [&str; 1] = ["o9-svc"];

/// The O-9 service, sealed by `owner` with the firing limit `bound` (none: undeclared).
fn o9_store(bound: Option<u64>) -> String {
    match bound {
        Some(bound) => {
            format!(r#"{{% contract @"o9-svc"(_) = {{ {O9_LOOP} }} %}}[ owner ; {bound} ]"#)
        }
        None => format!(r#"{{% contract @"o9-svc"(_) = {{ {O9_LOOP} }} %}}[ owner ]"#),
    }
}

/// The limit that casper fills into the undeclared seal of its O-9 service: the signed phloLimit of
/// the install, 50,000 (meter_block_spec.rs `envelope(&sealed, 1, &alice, funding, 1)`; meter.rs
/// `fill_firing_limits(term, contract.controls().terms().limit)`).
const O9_CASPER_FILLED_BOUND: u64 = 50_000;
/// The share of each casper O-9 run: free 48,993 over 3 runs (JP/builds/test-j2-1.log:1406).
const O9_CASPER_SHARE: u64 = 16_331;
/// The budget of `owner` in the first O-9 runs.
const SHARE: u64 = 50_000;

// Added by the ca-canary merge of 2026-11-28 (B2; R1D part 4, o9-b2-acceptance.patch): the
// covered control.
const COVERED_STORE: &str =
    r#"{% contract @"cov-svc"(_) = { @"cov-out"!(1) | @"cov-out"!(2) } %}[ owner ; 100000 ]"#;
const COVERED_RUN: &str = r#"@"cov-svc"!(0)"#;
const COVERED_NAMES: [&str; 2] = ["cov-svc", "cov-out"];

/// The client writes and calls its own contract in its run.
const CLIENT_RUN: &str =
    r#"contract @"plain-svc"(_) = { @"plain-out"!(1) | @"plain-out"!(2) } | @"plain-svc"!(0)"#;
/// `storer` writes the contract without a seal; the client calls it.
const WRITER_STORE: &str = r#"contract @"plain-svc"(_) = { @"plain-out"!(1) | @"plain-out"!(2) }"#;
const WRITER_RUN: &str = r#"@"plain-svc"!(0)"#;
const PLAIN_NAMES: [&str; 2] = ["plain-svc", "plain-out"];

/// What the fold of a played run says about firings, `owner` and `storer`.
struct Fold {
    firings: Vec<NativeFiringUsage>,
    exhausted: bool,
    owner_debits: BigInt,
    storer_debits: BigInt,
}

fn storer_custody() -> [u8; 32] {
    custody_of(&sig_to_cost_signature(&storer()).expect("the storer signature"))
}

fn fold(played: &Played, binding: &OwnerFundingBinding) -> Result<Fold, String> {
    with_priced_contract(LIMIT, WEIGHTS, FIRE_PRICE, |contract| {
        let checked = contract
            .check_operation_journal_with_owners(
                played.recording.session,
                &played.recording,
                Arc::clone(&played.operations),
                journal_limits(),
                Some(binding),
            )
            .map_err(|error| format!("journal: {error:?}"))?;
        let debits = |custody: [u8; 32]| {
            checked
                .budget_evidence()
                .owner()
                .map(|fold| fold.ledger().debits().get(&custody))
                .unwrap_or(U256::ZERO)
        };
        Ok(Fold {
            firings: checked.firings().to_vec(),
            exhausted: checked.any_exhausted(),
            owner_debits: exact(debits(custody_of(&named("owner")))),
            storer_debits: exact(debits(storer_custody())),
        })
    })
}

/// The client part of a run in phlo: the whole usage (`used` counts the whole charge, execution.rs
/// `reserve_with_owner_usage`) less the owners' usage, their debits at the writer's price.
fn client_part(played: &Played, view: &Fold) -> BigInt {
    BigInt::from(played.recording.used)
        - (&view.owner_debits + &view.storer_debits) / BigInt::from(STORE_PRICE)
}

fn refusals(played: &Played) -> usize {
    played.operations.iter().map(|row| row.refusals.len()).sum()
}

/// Who each region of an observation names: `owner` (with its firing limit), the client `firer`,
/// the `storer` (with its firing limit), Unit or another signature.
fn region_tags(authority: &models::rhoapi::CostAuthority) -> String {
    let firer_signature = sig_to_cost_signature(&firer()).expect("the firer signature");
    let storer_signature = sig_to_cost_signature(&storer()).expect("the storer signature");
    authority
        .regions
        .iter()
        .map(|region| match region.signature.as_ref() {
            None => "none".to_string(),
            Some(signature) if *signature == named("owner") => {
                format!("owner@{:?}", region.firing_limit)
            }
            Some(signature) if *signature == firer_signature => "firer".to_string(),
            Some(signature) if *signature == storer_signature => {
                format!("storer@{:?}", region.firing_limit)
            }
            Some(signature) if is_unit_cost_signature(signature) => "unit".to_string(),
            Some(_) => "other".to_string(),
        })
        .collect::<Vec<_>>()
        .join("+")
}

fn attempts(played: &Played) -> String {
    played
        .recording
        .attempts
        .iter()
        .map(|attempt| {
            format!(
                "{:?}/[{}]/granted {}/refused {}/scope {:?}/firing {:?}",
                attempt.occurrence.stage,
                region_tags(&attempt.observation.authority),
                attempt.granted,
                attempt.owner_refused,
                attempt.scope,
                attempt.firing.as_ref().map(|firing| firing.bound)
            )
        })
        .collect::<Vec<_>>()
        .join("; ")
}

async fn counts(played: &Played, names: &[&str]) -> Vec<usize> {
    let mut counts = Vec::with_capacity(names.len());
    for name in names {
        counts.push(played.space.get_data(&channel(name)).await.len());
    }
    counts
}

/// Plays `run` over `store` with `binding`, prints what play, the fold and replay give, and
/// returns the play, the fold and the replay.
async fn observe(
    case: &str,
    store: &str,
    run: &str,
    names: &[&str],
    binding: &Arc<OwnerFundingBinding>,
) -> (Played, Result<Fold, String>, Result<Replayed, String>) {
    let played = play(store, run, case.as_bytes(), binding).await;
    let folded = fold(&played, binding);
    println!(
        "O9R {case} play: outcome {:?} summary {:?} used {} limit {:?} attempts {} [{}] journal rows {} \
         refusals {} data {:?}",
        played.outcome.0,
        played.outcome.1,
        played.recording.used,
        played.recording.limit,
        played.recording.attempts.len(),
        attempts(&played),
        played.operations.len(),
        refusals(&played),
        counts(&played, names).await,
    );
    match &folded {
        Ok(view) => println!(
            "O9R {case} fold: firings {:?} any exhausted {} owner debits {} storer debits {} client \
             part {}",
            view.firings
                .iter()
                .map(|firing| (firing.bound, firing.charged, firing.exhausted))
                .collect::<Vec<_>>(),
            view.exhausted,
            view.owner_debits,
            view.storer_debits,
            client_part(&played, view)
        ),
        Err(error) => println!("O9R {case} fold: {error}"),
    }
    let replayed = replay(
        &played,
        &played.recording,
        Arc::clone(&played.operations),
        binding,
        names,
    )
    .await;
    match &replayed {
        Ok(replayed) => println!(
            "O9R {case} replay: outcome {:?} summary {:?} complete {:?} usage {:?} (play {}) data \
             equal {}",
            replayed.outcome.0,
            replayed.outcome.1,
            replayed.complete,
            replayed.usage,
            played.recording.used,
            replayed.data == played_data(&played, names).await
        ),
        Err(error) => println!("O9R {case} replay: rejected: {error}"),
    }
    (played, folded, replayed)
}

// Added by the ca-canary merge of 2026-11-28 (B2; R1D part 4, o9-b2-acceptance.patch).
/// R-14: the body of `owner`'s continuation runs in `owner`'s firing, whose bound is 1, so the
/// firing exhausts and fails the run (FiringExhaustedOutcome), in play and in replay.
#[tokio::test]
async fn r14_the_owner_pays_the_body_and_the_firing_exhausts_at_bound_1() {
    let funded = binding(&[]);
    let (played, folded, replayed) = observe("r14", R14_STORE, R14_RUN, &R14_NAMES, &funded).await;
    let view = folded.expect("the journal checks");
    assert!(
        format!("{:?}", played.outcome.0).contains("FiringExhausted"),
        "the exhausted firing fails the run: {:?}",
        played.outcome.0
    );
    assert!(view.exhausted, "a firing of the run ended exhausted");
    assert!(
        view.firings.len() == 1
            && view.firings[0].exhausted
            && view.firings[0].charged == view.firings[0].bound,
        "the firing is listed as exhausted: {:?}",
        view.firings
    );
    assert!(
        view.owner_debits > BigInt::from(0),
        "the owner pays its firing"
    );
    assert_replays(&played, replayed, &R14_NAMES, "r14").await;
}

/// Who pays the body: bodies of 0, 1 and 2 sends under a covering bound. Each send is drawn from
/// `owner`, and the client part does not depend on the body.
#[tokio::test]
async fn who_pays_the_body_the_owner_not_the_client() {
    let mut client_parts = Vec::with_capacity(BODY_STORES.len());
    let mut owner_debits = Vec::with_capacity(BODY_STORES.len());
    for (sends, store) in BODY_STORES.iter().enumerate() {
        let funded = binding(&[]);
        let case = format!("body-{sends}");
        let (played, folded, replayed) =
            observe(&case, store, BODY_RUN, &BODY_NAMES, &funded).await;
        let view = folded.expect("the journal checks");
        assert!(played.outcome.0.is_ok(), "{case}: {:?}", played.outcome.0);
        assert_replays(&played, replayed, &BODY_NAMES, &case).await;
        client_parts.push(client_part(&played, &view));
        owner_debits.push(view.owner_debits);
    }
    println!("O9R body client parts {client_parts:?} owner debits {owner_debits:?}");
    assert!(
        client_parts.windows(2).all(|pair| pair[0] == pair[1]),
        "the client part does not depend on the body: {client_parts:?}"
    );
    assert!(
        owner_debits.windows(2).all(|pair| pair[0] < pair[1]),
        "each send of the body is drawn from the owner: {owner_debits:?}"
    );
}

/// O-9 as casper runs it: the undeclared limit is filled with the install's phloLimit, 50,000, and
/// the owner's share is 16,331. The share does not cover the bound, so the paper's rule (F:367-368,
/// D120, D125) refuses the COMM: no firing and no owner draw.
#[tokio::test]
async fn o9_casper_shape_an_unheld_bound_does_not_fire() {
    let shared = binding(&[("owner", O9_CASPER_SHARE)]);
    let store = o9_store(Some(O9_CASPER_FILLED_BOUND));
    let (played, folded, replayed) = observe("o9-casper", &store, O9_RUN, &O9_NAMES, &shared).await;
    let view = folded.expect("the journal checks");
    assert!(played.outcome.0.is_ok(), "{:?}", played.outcome.0);
    assert!(refusals(&played) >= 1, "the owner refuses the COMM");
    assert!(view.firings.is_empty(), "{:?}", view.firings);
    assert_eq!(view.owner_debits, BigInt::from(0));
    assert_replays(&played, replayed, &O9_NAMES, "o9-casper").await;
}

// Added by the ca-canary merge of 2026-11-28 (B2; R1D part 4, o9-b2-acceptance.patch).
/// O-9 with the casper share and a declared bound that the share covers: the owner draws, at most
/// its share.
#[tokio::test]
async fn o9_casper_share_covered_bound_the_owner_draws_at_most_its_share() {
    let shared = binding(&[("owner", O9_CASPER_SHARE)]);
    let store = o9_store(Some(1_000));
    let (played, folded, replayed) =
        observe("o9-covered", &store, O9_RUN, &O9_NAMES, &shared).await;
    let view = folded.expect("the journal checks");
    assert!(
        view.owner_debits > BigInt::from(0),
        "the service's work is drawn from its owner"
    );
    assert!(
        view.owner_debits <= BigInt::from(O9_CASPER_SHARE),
        "the owner draws at most its share"
    );
    assert_replays(&played, replayed, &O9_NAMES, "o9-covered").await;
}

// Added by the ca-canary merge of 2026-11-28 (B2; R1D part 4, o9-b2-acceptance.patch).
/// O-9 with a declared bound of 100 and a budget of 50,000.
#[tokio::test]
async fn o9_declared_bound_the_owner_draws_at_most_its_share() {
    let shared = binding(&[("owner", SHARE)]);
    let store = o9_store(Some(100));
    let (played, folded, replayed) =
        observe("o9-declared", &store, O9_RUN, &O9_NAMES, &shared).await;
    let view = folded.expect("the journal checks");
    assert!(
        view.owner_debits > BigInt::from(0),
        "the service's work is drawn from its owner"
    );
    assert!(
        view.owner_debits <= BigInt::from(SHARE),
        "the owner draws at most its share"
    );
    assert_replays(&played, replayed, &O9_NAMES, "o9-declared").await;
}

/// O-9 with an undeclared limit that no deployment filled (this harness does not run
/// `fill_firing_limits`): a gated seal without a limit opens no firing (firing.rs `firing_plan`).
#[tokio::test]
async fn o9_unfilled_limit_opens_no_firing_and_the_owner_draws_at_most_its_share() {
    let shared = binding(&[("owner", SHARE)]);
    let store = o9_store(None);
    let (played, folded, replayed) =
        observe("o9-unfilled", &store, O9_RUN, &O9_NAMES, &shared).await;
    let view = folded.expect("the journal checks");
    assert!(view.firings.is_empty(), "{:?}", view.firings);
    assert!(view.owner_debits > BigInt::from(0));
    assert!(view.owner_debits <= BigInt::from(SHARE));
    assert_replays(&played, replayed, &O9_NAMES, "o9-unfilled").await;
}

// Added by the ca-canary merge of 2026-11-28 (B2; R1D part 4, o9-b2-acceptance.patch).
/// Control: a seal whose bound covers the body's work. The owner pays within its firing.
#[tokio::test]
async fn control_covered_bound_the_owner_pays_within_its_firing() {
    let funded = binding(&[]);
    let (played, folded, replayed) = observe(
        "covered",
        COVERED_STORE,
        COVERED_RUN,
        &COVERED_NAMES,
        &funded,
    )
    .await;
    let view = folded.expect("the journal checks");
    assert!(played.outcome.0.is_ok(), "{:?}", played.outcome.0);
    assert!(!view.exhausted);
    assert!(
        view.firings.len() == 1
            && !view.firings[0].exhausted
            && view.firings[0].charged > 0
            && view.firings[0].charged <= view.firings[0].bound,
        "the firing is charged within its bound: {:?}",
        view.firings
    );
    assert!(
        view.owner_debits > BigInt::from(0),
        "the owner pays its firing"
    );
    assert_eq!(counts(&played, &COVERED_NAMES).await, vec![0, 2]);
    assert_replays(&played, replayed, &COVERED_NAMES, "covered").await;
}

/// Control: the client writes and calls its own contract. No firing; the client pays the body.
#[tokio::test]
async fn control_client_written_body_the_client_pays() {
    let funded = binding(&[]);
    let (played, folded, replayed) =
        observe("client-body", "Nil", CLIENT_RUN, &PLAIN_NAMES, &funded).await;
    let view = folded.expect("the journal checks");
    assert!(played.outcome.0.is_ok(), "{:?}", played.outcome.0);
    assert!(view.firings.is_empty(), "{:?}", view.firings);
    assert_eq!(view.owner_debits, BigInt::from(0));
    assert_eq!(view.storer_debits, BigInt::from(0));
    assert!(played.recording.used > 0, "the client pays the body");
    assert_eq!(counts(&played, &PLAIN_NAMES).await, vec![0, 2]);
    assert_replays(&played, replayed, &PLAIN_NAMES, "client-body").await;
}

/// Control: `storer` writes the contract without a seal. Its firing is `storer`'s, with the
/// storer's phloLimit as its bound, and `storer` pays the body.
#[tokio::test]
async fn control_unsealed_stored_contract_is_paid_by_its_writer() {
    let funded = binding(&[]);
    let (played, folded, replayed) = observe(
        "writer-body",
        WRITER_STORE,
        WRITER_RUN,
        &PLAIN_NAMES,
        &funded,
    )
    .await;
    let view = folded.expect("the journal checks");
    assert!(played.outcome.0.is_ok(), "{:?}", played.outcome.0);
    assert!(
        view.firings.len() == 1
            && view.firings[0]
                .payer
                .iter()
                .any(|custody| *custody == storer_custody()),
        "the firing is the writer's: {:?}",
        view.firings
    );
    assert!(
        view.storer_debits > BigInt::from(0),
        "the writer pays the body"
    );
    assert_eq!(view.owner_debits, BigInt::from(0));
    assert_eq!(counts(&played, &PLAIN_NAMES).await, vec![0, 2]);
    assert_replays(&played, replayed, &PLAIN_NAMES, "writer-body").await;
}

/// A process seal can declare a firing limit: `[# { P } ; n]` keeps `n` (the form of the proposed
/// casper O-9 seal).
#[test]
fn a_process_seal_keeps_its_declared_limit() {
    let par = Compiler::source_to_adt(r#"{% Nil %}[# { Nil } ; 5000]"#)
        .expect("a process seal with a declared limit compiles");
    assert_eq!(
        par.cost_signed_terms
            .iter()
            .map(|term| term.firing_limit)
            .collect::<Vec<_>>(),
        vec![Some(5000)]
    );
}

// ---- Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, design C+): the
// shapes of R-a under design C+. The continuation's seal (C) pays every measure of a COMM row, and
// each region of a data seal outside C (D) pays only its cell when a region of C has units > 0.
// The values are those of the ruling (lanes/ARB, section 2 table), at the store price 7 and the
// client price 11; each signer of these runs has 5 units.

/// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution): the COMM rows of
/// `played`, each with the usage that the contract of the client run prepares for it.
fn comm_rows(played: &Played) -> Vec<(Arc<ByteObservation>, u64)> {
    let limits = NativePhloRegionLimits {
        regions: 1_000,
        encoded_authority_bytes: 10_000_000,
    };
    with_priced_contract(LIMIT, WEIGHTS, FIRE_PRICE, |contract| {
        played
            .recording
            .attempts
            .iter()
            .filter(|attempt| attempt.observation.kind == AuthorityByteEventKind::Comm)
            .map(|attempt| {
                let prepared = contract
                    .prepare(Arc::clone(&attempt.observation), limits)
                    .expect("the COMM row prepares");
                (Arc::clone(&attempt.observation), prepared.usage())
            })
            .collect()
    })
}

/// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution): who each region of
/// `observation` names, at which price, and whether its data-only bit is set (`cell`: it pays only
/// its cell). The list is sorted.
fn payers(observation: &ByteObservation) -> Vec<String> {
    let firer_signature = sig_to_cost_signature(&firer()).expect("the firer signature");
    let storer_signature = sig_to_cost_signature(&storer()).expect("the storer signature");
    let mut payers: Vec<String> = observation
        .authority
        .regions
        .iter()
        .enumerate()
        .map(|(position, region)| {
            let tag = match region.signature.as_ref() {
                Some(signature) if *signature == named("owner") => "owner",
                Some(signature) if *signature == firer_signature => "firer",
                Some(signature) if *signature == storer_signature => "storer",
                Some(signature) if is_unit_cost_signature(signature) => "unit",
                Some(_) => "other",
                None => "none",
            };
            let price = exact(stored_price(&region.price).expect("a 32-byte region price"));
            match data_only_bit(&observation.data_only, position) {
                true => format!("{tag}@{price} cell"),
                false => format!("{tag}@{price}"),
            }
        })
        .collect();
    payers.sort();
    payers
}

/// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution): the one COMM row of
/// `played`.
fn one_comm_row(played: &Played, case: &str) -> (Arc<ByteObservation>, u64) {
    let mut rows = comm_rows(played);
    assert_eq!(rows.len(), 1, "{case}: one COMM row: {}", attempts(played));
    rows.pop().expect("one COMM row")
}

/// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, design C+): datum-peek.
/// The client peeks a persistent datum of `storer`. The client's receive is C and pays the whole
/// row, 5 x (1 + 688 + 128) = 4085, and the datum's region is D and pays its cell, 5, which
/// `storer` pays at its price 7: 35, not 28595. The run uses 3900 + 4090 = 7990, which the client
/// part 7985 and the owner part 5 cover exactly. It binds EachMeasurePaidOnce (control
/// EveryRegion) and MeteredIdentity (control PaidUsageRouting: the client part would leave 12070
/// used).
#[tokio::test]
async fn a_peeked_datum_pays_its_writer_one_cell_and_the_client_the_bytes() {
    let funded = binding(&[]);
    let names = ["grant-slot"];
    let (played, folded, replayed) = observe(
        "datum-peek",
        r#"@"grant-slot"!!(1)"#,
        r#"for (@x <<- @"grant-slot") { Nil }"#,
        &names,
        &funded,
    )
    .await;
    let view = folded.expect("the journal checks");
    assert!(played.outcome.0.is_ok(), "{:?}", played.outcome.0);
    let (row, usage) = one_comm_row(&played, "datum-peek");
    assert_eq!(payers(&row), vec!["firer@11", "storer@7 cell"]);
    assert_eq!(usage, 4090);
    assert_eq!(played.recording.used, 7990);
    assert_eq!(view.storer_debits, BigInt::from(35));
    assert_eq!(view.owner_debits, BigInt::from(0));
    assert_eq!(client_part(&played, &view), BigInt::from(7985));
    assert_replays(&played, replayed, &names, "datum-peek").await;
}

/// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, design C+): shapes a1,
/// a2, a3 and d. The client's undecorated send fires a stored continuation: a receive sealed by
/// `owner` (a1), an undecorated receive of `storer` (a2, D75), the two-send contract of the
/// writer-pays control (a3) and a contract with a Nil body (d). The continuation is C and pays the
/// whole row, and the client's send is D and pays its cell, 5. Each case lists the payers of the
/// COMM row, its usage, the usage of the run and, where the ruling gives them, the client part
/// and the debits of `storer`. It binds ContinuationPaysItsWork (control OwnerOnly) and
/// EachMeasurePaidOnce (control EveryRegion).
#[tokio::test]
async fn a_stored_continuation_pays_the_bytes_and_the_clients_send_one_cell() {
    struct Shape {
        case: &'static str,
        store: &'static str,
        run: &'static str,
        names: &'static [&'static str],
        payers: [&'static str; 2],
        row: u64,
        used: u64,
        client: Option<i64>,
        storer: Option<i64>,
    }
    let shapes = [
        Shape {
            case: "ra-a1",
            store: r#"{% for (@x <- @"ra-a1") { @"ra-a1-out"!(x) } %}[ owner ]"#,
            run: r#"@"ra-a1"!(5)"#,
            names: &["ra-a1", "ra-a1-out"],
            payers: ["firer@11 cell", "owner@7"],
            row: 822,
            used: 5334,
            client: Some(3810),
            storer: Some(0),
        },
        Shape {
            case: "ra-a2",
            store: r#"for (@x <- @"ra-a2") { @"ra-a2-out"!(x) }"#,
            run: r#"@"ra-a2"!(5)"#,
            names: &["ra-a2", "ra-a2-out"],
            payers: ["firer@11 cell", "storer@7"],
            row: 4090,
            used: 11720,
            client: None,
            storer: None,
        },
        Shape {
            case: "writer-body",
            store: WRITER_STORE,
            run: WRITER_RUN,
            names: &PLAIN_NAMES,
            payers: ["firer@11 cell", "storer@7"],
            row: 4060,
            used: 15535,
            client: None,
            storer: Some(81935),
        },
        Shape {
            case: "ra-d",
            store: r#"contract @"svc"(_) = { Nil }"#,
            run: r#"@"svc"!(0)"#,
            names: &["svc"],
            payers: ["firer@11 cell", "storer@7"],
            row: 4060,
            used: 7855,
            client: Some(3800),
            storer: Some(28385),
        },
    ];
    for shape in shapes {
        let funded = binding(&[]);
        let (played, folded, replayed) =
            observe(shape.case, shape.store, shape.run, shape.names, &funded).await;
        let view = folded.expect("the journal checks");
        assert!(
            played.outcome.0.is_ok(),
            "{}: {:?}",
            shape.case,
            played.outcome.0
        );
        let (row, usage) = one_comm_row(&played, shape.case);
        assert_eq!(payers(&row), shape.payers, "{}", shape.case);
        assert_eq!(usage, shape.row, "{}", shape.case);
        assert_eq!(played.recording.used, shape.used, "{}", shape.case);
        if let Some(client) = shape.client {
            assert_eq!(
                client_part(&played, &view),
                BigInt::from(client),
                "{}",
                shape.case
            );
        }
        if let Some(storer) = shape.storer {
            assert_eq!(view.storer_debits, BigInt::from(storer), "{}", shape.case);
        }
        assert_replays(&played, replayed, shape.names, shape.case).await;
    }
}

/// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, design C+): shape c.
/// The client peeks, in a later run, a persistent datum that it stored itself at price 7. The
/// datum has another origin than the client's receive, so it is another membrane (F:204, F:265):
/// the receive is C and pays the whole row, 4085, and the datum is D and pays its cell, 5. The run
/// uses 7960, not 12040. It binds EachMeasurePaidOnce (control EveryRegion).
#[tokio::test]
async fn the_clients_earlier_datum_is_another_membrane_that_pays_one_cell() {
    let funded = binding(&[]);
    let names = ["ra-c"];
    let played = play_by(
        firer(),
        r#"@"ra-c"!!(1)"#,
        r#"for (@x <<- @"ra-c") { Nil }"#,
        b"ra-c",
        &funded,
    )
    .await;
    assert!(played.outcome.0.is_ok(), "{:?}", played.outcome.0);
    let (row, usage) = one_comm_row(&played, "ra-c");
    assert_eq!(payers(&row), vec!["firer@11", "firer@7 cell"]);
    assert_eq!(usage, 4090);
    assert_eq!(played.recording.used, 7960);
    let replayed = replay(
        &played,
        &played.recording,
        Arc::clone(&played.operations),
        &funded,
        &names,
    )
    .await;
    assert_replays(&played, replayed, &names, "ra-c").await;
}

/// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, rule (ii)): shape b.
/// The client's undecorated send and undecorated receive meet in one run. Both are code of the
/// running deployment under one signer, price and limit, so identity (i) gives them one region:
/// the COMM row has one region, no mask and the usage 4085, and the run uses 11755, not 15840. It
/// binds OneCellPerMembrane (control PerRegionCell).
#[tokio::test]
async fn a_send_and_a_receive_of_one_run_are_one_region() {
    let funded = binding(&[]);
    let names = ["ra-b"];
    let (played, _, replayed) = observe(
        "ra-b",
        "Nil",
        r#"@"ra-b"!(1) | for (@x <- @"ra-b") { Nil }"#,
        &names,
        &funded,
    )
    .await;
    assert!(played.outcome.0.is_ok(), "{:?}", played.outcome.0);
    let (row, usage) = one_comm_row(&played, "ra-b");
    assert_eq!(payers(&row), vec!["firer@11"]);
    assert!(row.data_only.is_empty());
    assert_eq!(usage, 4085);
    assert_eq!(played.recording.used, 11755);
    assert_replays(&played, replayed, &names, "ra-b").await;
}

/// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, the mask): two peeks
/// of a persistent datum of `storer`. Each COMM gives the datum's region a fresh identity from its
/// own identity (the persistent rekey), so each row holds another region of `storer`, and `storer`
/// pays two cells, 2 x 35. In each row the data-only bit is set at the position of the rekeyed
/// identity, and at no other position. The attribution models do not model the rekey, so this test
/// binds that premise.
#[tokio::test]
async fn two_peeks_of_a_persistent_datum_pay_two_cells_and_the_mask_follows_the_rekey() {
    let funded = binding(&[]);
    let names = ["grant-slot"];
    let (played, folded, replayed) = observe(
        "two-peeks",
        r#"@"grant-slot"!!(1)"#,
        r#"for (@x <<- @"grant-slot") { Nil } | for (@y <<- @"grant-slot") { Nil }"#,
        &names,
        &funded,
    )
    .await;
    let view = folded.expect("the journal checks");
    assert!(played.outcome.0.is_ok(), "{:?}", played.outcome.0);
    let stored = played.space.get_data(&channel("grant-slot")).await;
    assert_eq!(stored.len(), 1, "the persistent datum stays");
    let stored_key: [u8; 32] = stored[0]
        .a
        .cost_authority
        .as_ref()
        .expect("the datum has a seal")
        .regions[0]
        .instance_id
        .as_slice()
        .try_into()
        .expect("a 32-byte identity");
    let persistent: std::collections::BTreeSet<[u8; 32]> = [stored_key].into_iter().collect();
    let rows = comm_rows(&played);
    assert_eq!(rows.len(), 2, "{}", attempts(&played));
    let mut rekeyed = Vec::with_capacity(rows.len());
    for (row, usage) in &rows {
        assert_eq!(payers(row), vec!["firer@11", "storer@7 cell"]);
        assert_eq!(*usage, 4090);
        let key = rekeyed_key(stored_key, &persistent, row.event_id);
        assert_ne!(key, stored_key);
        let position = row
            .authority
            .regions
            .iter()
            .position(|region| region.instance_id.as_slice() == key.as_slice())
            .expect("the rekeyed identity is in the row");
        for index in 0..row.authority.regions.len() {
            assert_eq!(data_only_bit(&row.data_only, index), index == position);
        }
        rekeyed.push(key);
    }
    assert_ne!(
        rekeyed[0], rekeyed[1],
        "each peek is another cell of storer"
    );
    assert_eq!(view.storer_debits, BigInt::from(2 * 35));
    assert_replays(&played, replayed, &names, "two-peeks").await;
}

/// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, the mask): replay
/// recomputes the mask of each COMM and compares the observation with the recorded attempt. The
/// datum-peek recording with the two bits of its COMM mask swapped is still canonical, and replay
/// rejects it in the evaluation with the observation mismatch. The honest recording replays. It
/// binds the premise of the attribution models that replay reads the mask that play wrote.
#[tokio::test]
async fn a_flipped_mask_bit_fails_replay_with_observation() {
    let funded = binding(&[]);
    let names = ["grant-slot"];
    let played = play(
        r#"@"grant-slot"!!(1)"#,
        r#"for (@x <<- @"grant-slot") { Nil }"#,
        b"datum-peek",
        &funded,
    )
    .await;
    assert!(played.outcome.0.is_ok(), "{:?}", played.outcome.0);
    let honest = replay(
        &played,
        &played.recording,
        Arc::clone(&played.operations),
        &funded,
        &names,
    )
    .await;
    assert_replays(&played, honest, &names, "honest").await;
    let index = played
        .recording
        .attempts
        .iter()
        .position(|attempt| attempt.observation.kind == AuthorityByteEventKind::Comm)
        .expect("a COMM attempt");
    let mut flipped = played.recording.attempts[index]
        .observation
        .as_ref()
        .clone();
    assert_eq!(flipped.authority.regions.len(), 2);
    assert!(matches!(flipped.data_only.as_slice(), [0b01] | [0b10]));
    flipped.data_only[0] ^= 0b11;
    let mut recording = played.recording.clone();
    let mut attempts = recording.attempts.to_vec();
    attempts[index].observation = Arc::new(flipped);
    recording.attempts = attempts.into();
    let replayed = replay(
        &played,
        &recording,
        Arc::clone(&played.operations),
        &funded,
        &names,
    )
    .await;
    let errors = match replayed {
        Ok(replayed) => {
            assert!(
                replayed.outcome.0.is_err() || replayed.complete.is_err(),
                "replay accepted the flipped mask"
            );
            format!("{:?} {:?}", replayed.outcome.0, replayed.complete)
        }
        Err(error) => panic!("the flipped mask is rejected before the evaluation: {error}"),
    };
    assert!(
        errors.contains("native replay observation differs from its checked attempt"),
        "{errors}"
    );
}

// ---- Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, decision 9): held
// reducers. An owner body runs a process that the client sent (Rule H). The process runs in a held
// reducer for the client, and its send meets the client's receive. That send and that receive have
// the form of shape b, so one region of the client pays 4085 for their COMM, and a second region of
// the client adds its cell, 5.
// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305): no reducer is held. An owner body
// runs a process that the client sent under the owner's membrane, so the process's send is the
// owner's surface: a region of owner at the owner's price 7, with the entropy identity of a fired
// owner body. Its COMM with the client's receive has two membranes: the client's receive is C and
// pays the row, and the owner's send is D and pays its cell. The datum carries the owner's region,
// whose signature is one ground and which has no firing limit, in place of the client's region,
// whose signature co-signs five grounds and which has the run's firing limit 1,000,000. So the
// datum's encoding is 58 bytes shorter: 630 transfer bytes, not 688 (52 bytes of signature, 4 of
// firing limit and 2 of length prefixes). C pays 5 x (1 + 630 + 128) = 3795, and D pays its cell
// at the one unit of its signature, 1, so the row pays 3796.

/// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, decision 9): the deploy
/// id of a run with the deploy seed `seed`, as `RuntimeBudget::set_deploy_signature_funded` derives
/// it.
fn running_deploy_id(seed: &[u8]) -> [u8; 32] {
    match envelope_sig_single(seed) {
        Sig::Quote(hash) => hash[..32].try_into().expect("a 32-byte deploy id"),
        other => panic!("a deploy seed gives a quote, not {other:?}"),
    }
}

// Removed by the ca-canary merge of 2026-12-01 (DR-146; F:305): the send of a received process is
// the owner's surface, so no COMM row of these tests has only regions of `firer`
// (`one_client_row`). No commit holds the text, so it stays here as a comment. It was:
// /// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, decision 9): the one
// /// COMM row of `played` whose every region is a region of `firer`: the COMM of the held process's
// /// send with the client's receive. It prints the payers and the usage of the row.
// fn one_client_row(played: &Played, case: &str) -> (Arc<ByteObservation>, u64) {
//     let firer_signature = sig_to_cost_signature(&firer()).expect("the firer signature");
//     let mut rows: Vec<(Arc<ByteObservation>, u64)> = comm_rows(played)
//         .into_iter()
//         .filter(|(row, _)| {
//             row.authority
//                 .regions
//                 .iter()
//                 .all(|region| region.signature.as_ref() == Some(&firer_signature))
//         })
//         .collect();
//     assert_eq!(
//         rows.len(),
//         1,
//         "{case}: one COMM row of the client alone: {}",
//         attempts(played)
//     );
//     let (row, usage) = rows.pop().expect("one COMM row of the client alone");
//     println!("D9 {case}: payers {:?} usage {usage}", payers(&row));
//     (row, usage)
// }

/// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, decision 9): the region
/// of `row` whose data-only bit is clear (C, the client's receive) has identity (i) with the deploy
/// id of `seed`, and the region whose bit is set (D, the held process's send) keeps the entropy
/// identity.
fn assert_receive_origin_and_send_entropy(row: &ByteObservation, seed: &[u8]) {
    let deploy_id = running_deploy_id(seed);
    for (position, region) in row.authority.regions.iter().enumerate() {
        assert_eq!(
            has_origin_identity(region, &deploy_id),
            !data_only_bit(&row.data_only, position),
            "region {position} of {row:?}"
        );
    }
}

/// Added by the ca-canary merge of 2026-12-01 (DR-146; F:305; ARB3 Q6): the introduction, transfer
/// and trace bytes of the COMM row `row`.
fn row_bytes(row: &ByteObservation) -> Option<(u64, u64, u64)> {
    row.measurement.as_ref().map(|charge| {
        (
            charge.introduction_bytes,
            charge.transfer_bytes,
            charge.trace_bytes,
        )
    })
}

/// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, decision 9): the client
/// sends a process to an owner body in this run, and the body runs it (path 1: the holder comes
/// from the data seal of the fired body). The held seal is the client's region of identity (i)
/// with the running deploy id, so the held reducer applies rule (ii). The process's send and the
/// client's receive are then one region, and their COMM row pays 4085, as in shape b. It binds
/// OneCellPerMembrane (control HeldNeverOrigin: two regions of the client, and the row pays 4090).
///
/// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305; ARB3 Q6): re-specified. The owner
/// body runs the client's process under the owner's membrane, so the process's send is the owner's
/// surface, with the entropy identity of a fired owner body. The COMM of that send with the
/// client's receive, the second COMM of the run, has two membranes: the client's receive is C and
/// pays the row, and the owner's send is D and pays its cell, so the row pays 3796, as the note
/// before `running_deploy_id` derives. The test was
/// `a_held_process_of_the_running_deployment_pays_one_cell`.
#[tokio::test]
async fn a_received_process_of_the_running_deployment_sends_as_the_owner() {
    let funded = binding(&[]);
    let names = ["d9-run-in", "d9ra"];
    let (played, _, replayed) = observe(
        "d9-run",
        r#"for ({% @code <- @"d9-run-in" %}[ owner ]) { code }"#,
        r#"@"d9-run-in"!({ @"d9ra"!(1) }) | for (@x <- @"d9ra") { Nil }"#,
        &names,
        &funded,
    )
    .await;
    assert!(played.outcome.0.is_ok(), "{:?}", played.outcome.0);
    // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305; ARB3 Q6). It was:
    // let (row, usage) = one_client_row(&played, "d9-run");
    // assert_eq!(payers(&row), vec!["firer@11"]);
    // assert!(row.data_only.is_empty());
    // assert!(has_origin_identity(
    //     &row.authority.regions[0],
    //     &running_deploy_id(b"d9-run")
    // ));
    // assert_eq!(usage, 4085);
    let mut rows = comm_rows(&played);
    assert_eq!(
        rows.len(),
        2,
        "d9-run: the COMM on d9-run-in and the COMM on d9ra: {}",
        attempts(&played)
    );
    let (row, usage) = rows.pop().expect("the COMM on d9ra");
    println!("D9 d9-run: payers {:?} usage {usage}", payers(&row));
    assert_eq!(payers(&row), vec!["firer@11", "owner@7 cell"]);
    assert_receive_origin_and_send_entropy(&row, b"d9-run");
    assert_eq!(row_bytes(&row), Some((0, 630, 128)));
    assert_eq!(usage, 3796);
    assert_replays(&played, replayed, &names, "d9-run").await;
}

/// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, decision 9): the client
/// stored a process in an earlier run at price 7, and an owner body of this run runs it (path 1).
/// The held seal has the origin of the earlier run, so it does not recompute under identity (i)
/// with the running deploy id, and the held reducer keeps the entropy identity. The process's send
/// is then another membrane than the client's receive: the receive is C and pays the whole row,
/// the send is D and pays its cell, and the row pays 4090. It binds MembraneIsOneOrigin (control
/// HeldAlwaysOrigin: one region for two origins, and the row pays 4085).
///
/// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305; ARB3 Q6): re-specified. The owner's
/// nested receive runs the process under the owner's membrane, so the process's send is the
/// owner's surface, with the entropy identity of a fired owner body. The COMM of that send with
/// the client's receive, the third COMM of the run, has the client's receive as C, which pays the
/// row, and the owner's send as D, which pays its cell: 3796, as the note before
/// `running_deploy_id` derives. The test was
/// `a_held_process_of_an_earlier_deployment_keeps_its_own_cell`.
#[tokio::test]
async fn a_received_process_of_an_earlier_deployment_sends_as_the_owner() {
    let funded = binding(&[]);
    let names = ["d9-box", "d9-trigger", "d9ea"];
    let played = play_by(
        firer(),
        r#"@"d9-box"!({ @"d9ea"!(1) }) |
           {% for (_ <- @"d9-trigger") { for (@code <- @"d9-box") { code } } %}[ owner ]"#,
        r#"@"d9-trigger"!(0) | for (@x <- @"d9ea") { Nil }"#,
        b"d9-earlier",
        &funded,
    )
    .await;
    assert!(played.outcome.0.is_ok(), "{:?}", played.outcome.0);
    // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305; ARB3 Q6). It was:
    // let (row, usage) = one_client_row(&played, "d9-earlier");
    // assert_eq!(payers(&row), vec!["firer@11", "firer@11 cell"]);
    let mut rows = comm_rows(&played);
    assert_eq!(
        rows.len(),
        3,
        "d9-earlier: the COMMs on d9-trigger, d9-box and d9ea: {}",
        attempts(&played)
    );
    let (row, usage) = rows.pop().expect("the COMM on d9ea");
    println!("D9 d9-earlier: payers {:?} usage {usage}", payers(&row));
    assert_eq!(payers(&row), vec!["firer@11", "owner@7 cell"]);
    assert_receive_origin_and_send_entropy(&row, b"d9-earlier");
    assert_eq!(row_bytes(&row), Some((0, 630, 128)));
    assert_eq!(usage, 3796);
    let replayed = replay(
        &played,
        &played.recording,
        Arc::clone(&played.operations),
        &funded,
        &names,
    )
    .await;
    assert_replays(&played, replayed, &names, "d9-earlier").await;
}

/// Added by the ca-canary merge of 2026-11-30 (the same-signer verdict of 2026-11-30; F:305): the
/// client stored a process in an earlier run at price 7, and a receive of the client in this run
/// takes the process and runs it. The holder of the process has the signature of its context, so
/// `held_switch` makes no switch, and the process runs inline, under the membrane of the
/// continuation (F:305). Its send is then a region of the client with identity (i) and the running
/// deploy id, and it joins the receive that it meets: the COMM row of the two has one region and
/// pays 4085. It binds OneCellPerMembrane for the inline place (control InlineKeepsDatumOrigin: the
/// send keeps the earlier origin of its datum, so the row has two regions and pays 4090, as in
/// `a_held_process_of_an_earlier_deployment_keeps_its_own_cell`). The COMM that takes the process
/// is the shape of `the_clients_earlier_datum_is_another_membrane_that_pays_one_cell`, and it
/// comes first, because the send exists only after it.
///
/// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305): `held_switch` is removed, and
/// every received process runs inline under the membrane of the continuation, so the expectation
/// is unchanged. The test named above is now
/// `a_received_process_of_an_earlier_deployment_sends_as_the_owner`.
#[tokio::test]
async fn an_earlier_datum_of_the_same_signer_runs_inline_and_pays_one_cell() {
    let funded = binding(&[]);
    let names = ["ss-box", "ssia"];
    let played = play_by(
        firer(),
        r#"@"ss-box"!({ @"ssia"!(1) })"#,
        r#"for (@code <- @"ss-box") { code } | for (@x <- @"ssia") { Nil }"#,
        b"same-signer",
        &funded,
    )
    .await;
    assert!(played.outcome.0.is_ok(), "{:?}", played.outcome.0);
    let firer_signature = sig_to_cost_signature(&firer()).expect("the firer signature");
    let rows: Vec<(Arc<ByteObservation>, u64)> = comm_rows(&played)
        .into_iter()
        .filter(|(row, _)| {
            row.authority
                .regions
                .iter()
                .all(|region| region.signature.as_ref() == Some(&firer_signature))
        })
        .collect();
    assert_eq!(
        rows.len(),
        2,
        "the COMM that takes the process and the COMM of its send: {}",
        attempts(&played)
    );
    let (taken, _) = &rows[0];
    assert_eq!(payers(taken), vec!["firer@11", "firer@7 cell"]);
    let (row, usage) = &rows[1];
    println!("same-signer: payers {:?} usage {usage}", payers(row));
    assert_eq!(payers(row), vec!["firer@11"]);
    assert!(row.data_only.is_empty());
    assert!(has_origin_identity(
        &row.authority.regions[0],
        &running_deploy_id(b"same-signer")
    ));
    assert_eq!(*usage, 4085);
    let replayed = replay(
        &played,
        &played.recording,
        Arc::clone(&played.operations),
        &funded,
        &names,
    )
    .await;
    assert_replays(&played, replayed, &names, "same-signer").await;
}

// Removed by the ca-canary merge of 2026-12-01 (DR-146; F:305; ARB3 Q6): no term is held, so the
// residual (g') is gone. `a_received_process_that_an_owners_nested_receive_runs_is_the_owners_surface`
// below replaces this test (ARB3). No commit holds the text, so it stays here as a comment. It was:
// /// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, decision 9): residual
// /// (g'). The client fires an owner body in this run, and the body stores a receive whose body
// /// uses the client's process, so the stored body holds the process in a held term (H2, H4). The
// /// client's send fires that receive in the same run, and the held term runs in a held reducer for
// /// the client (path 2). A held term carries no origin, so the held reducer keeps the entropy
// /// identity, although the process comes from the running deployment: the row pays 4090, one cell
// /// more than the one membrane's 4085. This is a residual outside the claims of the attribution
// /// models (ruling 5): reading the origin would need a new stored field, and no byte measure
// /// changes.
// #[tokio::test]
// async fn a_held_term_of_the_running_deployment_keeps_its_own_cell() {
//     let funded = binding(&[]);
//     let names = ["d9-term-in", "d9-term-go", "d9ta"];
//     let (played, _, replayed) = observe(
//         "d9-term",
//         r#"for ({% @code <- @"d9-term-in" %}[ owner ]) { for (@x <- @"d9-term-go") { code } }"#,
//         r#"@"d9-term-in"!({ @"d9ta"!(1) }) | @"d9-term-go"!(0) | for (@x <- @"d9ta") { Nil }"#,
//         &names,
//         &funded,
//     )
//     .await;
//     assert!(played.outcome.0.is_ok(), "{:?}", played.outcome.0);
//     let (row, usage) = one_client_row(&played, "d9-term");
//     assert_eq!(payers(&row), vec!["firer@11", "firer@11 cell"]);
//     assert_receive_origin_and_send_entropy(&row, b"d9-term");
//     assert_eq!(usage, 4090);
//     assert_replays(&played, replayed, &names, "d9-term").await;
// }

// Added by the ca-canary merge of 2026-12-01 (DR-146; F:305; ARB3 Q6): the replacement of
// `a_held_term_of_the_running_deployment_keeps_its_own_cell`. The client fires an owner body in
// this run, and the body stores a receive whose body uses the client's process. The client's send
// fires that nested receive in the same run. The nested receive runs the process under the
// owner's membrane, so the process's send is the owner's surface, with the entropy identity of a
// fired owner body. The COMM of that send with the client's receive, the third COMM of the run,
// has the client's receive as C, which pays the row, and the owner's send as D, which pays its
// cell: 3796, as the note before `running_deploy_id` derives.
#[tokio::test]
async fn a_received_process_that_an_owners_nested_receive_runs_is_the_owners_surface() {
    let funded = binding(&[]);
    let names = ["d9-term-in", "d9-term-go", "d9ta"];
    let (played, _, replayed) = observe(
        "d9-term",
        r#"for ({% @code <- @"d9-term-in" %}[ owner ]) { for (@x <- @"d9-term-go") { code } }"#,
        r#"@"d9-term-in"!({ @"d9ta"!(1) }) | @"d9-term-go"!(0) | for (@x <- @"d9ta") { Nil }"#,
        &names,
        &funded,
    )
    .await;
    assert!(played.outcome.0.is_ok(), "{:?}", played.outcome.0);
    let mut rows = comm_rows(&played);
    assert_eq!(
        rows.len(),
        3,
        "d9-term: the COMMs on d9-term-in, d9-term-go and d9ta: {}",
        attempts(&played)
    );
    let (row, usage) = rows.pop().expect("the COMM on d9ta");
    println!("D9 d9-term: payers {:?} usage {usage}", payers(&row));
    assert_eq!(payers(&row), vec!["firer@11", "owner@7 cell"]);
    assert_receive_origin_and_send_entropy(&row, b"d9-term");
    assert_eq!(row_bytes(&row), Some((0, 630, 128)));
    assert_eq!(usage, 3796);
    assert_replays(&played, replayed, &names, "d9-term").await;
}

// Added by the ca-canary merge of 2026-12-01 (DR-146; A7: at the reducer level, a client's code that
// an owner's contract receives and runs is work of the owner's firing, which charges it as it
// charges the same sends written in the contract's body (F:256, F:305)).
#[tokio::test]
async fn received_work_inside_a_firing_counts_toward_the_firing() {
    let names = ["a7-svc", "a7-out"];
    let run = r#"@"a7-svc"!({ @"a7-out"!(1) | @"a7-out"!(2) })"#;
    let mut firings = Vec::with_capacity(2);
    for (case, store) in [
        (
            "a7-inline",
            r#"{% contract @"a7-svc"(@code) = { @"a7-out"!(1) | @"a7-out"!(2) } %}[ owner ; 100000 ]"#,
        ),
        (
            "a7-received",
            r#"{% contract @"a7-svc"(@code) = { code } %}[ owner ; 100000 ]"#,
        ),
    ] {
        let funded = binding(&[]);
        let (played, folded, replayed) = observe(case, store, run, &names, &funded).await;
        let view = folded.expect("the journal checks");
        assert!(played.outcome.0.is_ok(), "{case}: {:?}", played.outcome.0);
        assert_eq!(
            counts(&played, &["a7-out"]).await,
            vec![2],
            "{case}: both sends run"
        );
        assert_replays(&played, replayed, &names, case).await;
        firings.push(
            view.firings
                .iter()
                .map(|firing| (firing.bound, firing.charged, firing.exhausted))
                .collect::<Vec<_>>(),
        );
    }
    assert!(
        firings[0].len() == 1 && firings[0][0].1 > 0,
        "the owner's firing charges the sends of its body: {:?}",
        firings[0]
    );
    assert_eq!(
        firings[1], firings[0],
        "(bound, charged, exhausted): the firing charges the received sends as it charges the same \
         sends in its body"
    );
}
