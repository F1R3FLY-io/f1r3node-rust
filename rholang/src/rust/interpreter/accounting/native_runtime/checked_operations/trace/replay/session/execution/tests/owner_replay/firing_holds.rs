//! Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; point 5): native replay of COMMs
//! that start a firing (rev1 :624-663 and :988-990; lane K section 6.3).
//!
//! A continuation sealed by `owner` with the firing limit 5 has a firing plan: the payer `owner`
//! holds `5 * STORE_PRICE` of its budget at candidacy, with the COMM share, all or nothing. Play
//! refuses a COMM whose share and hold do not fit, and records the plan of each COMM attempt.
//! Replay checks a refusal with the hold of the refused tuple's plan against the fold's remaining
//! budgets, which include the holds of earlier firings, and ties each recorded plan to the live
//! plan. The tests bind HoldRefusalCheckedFromRecord, FoldRemainingIncludesHolds and
//! ForgedPlanRejected (NativeFiringRecord.tla), with the controls RefusalWithoutHolds,
//! HoldsNotRecorded and LivePlanUnchecked.

use super::*;
use crate::rust::interpreter::accounting::native_runtime::RecordedFiring;

/// The firing limit that the seals of these tests declare.
const FIRING_LIMIT: u64 = 5;

const HOLD_STORE: &str = r#"{% for (@y <- @"p5-x") { Nil } %}[ owner ; 5 ]"#;
const HOLD_RUN: &str = r#"@"p5-x"!(1)"#;
const HOLD_NAMES: [&str; 1] = ["p5-x"];

/// Two continuations of `owner`, each with its own firing.
const TWO_STORE: &str = r#"
    {% for (@y <- @"p5-a") { Nil } %}[ owner ; 5 ] |
    {% for (@y <- @"p5-b") { Nil } %}[ owner ; 5 ]
"#;
const TWO_RUN: &str = r#"@"p5-a"!(1) | @"p5-b"!(1)"#;
const TWO_NAMES: [&str; 2] = ["p5-a", "p5-b"];

/// The firing fields that the attempts of `played` record, with their attempt indices.
fn recorded_firings(played: &Played) -> Vec<(usize, RecordedFiring)> {
    played
        .recording
        .attempts
        .iter()
        .enumerate()
        .filter_map(|(index, attempt)| attempt.firing.clone().map(|firing| (index, firing)))
        .collect()
}

/// The hold of the plan that the seals of these tests give: `owner` alone, at the price of the
/// run that stored the continuation, for the declared firing limit.
fn assert_owner_plan(firing: &RecordedFiring) -> u64 {
    assert_eq!(firing.bound, FIRING_LIMIT);
    assert_eq!(firing.payer, 0);
    assert_eq!(firing.holders.len(), 1);
    assert_eq!(firing.holders[0].0, named("owner"));
    assert_eq!(firing.holders[0].1, U256::from_u64(STORE_PRICE));
    FIRING_LIMIT * STORE_PRICE
}

/// The debits of `owner` in the fold of `played` under `binding`.
fn owner_debits(played: &Played, binding: &OwnerFundingBinding) -> u64 {
    let debits = with_priced_contract(LIMIT, WEIGHTS, FIRE_PRICE, |contract| {
        contract
            .check_operation_journal_with_owners(
                played.recording.session,
                &played.recording,
                Arc::clone(&played.operations),
                journal_limits(),
                Some(binding),
            )
            .expect("the journal checks")
            .budget_evidence()
            .owner()
            .expect("an owner fold")
            .ledger()
            .debits()
            .get(&custody_of(&named("owner")))
    });
    u64::try_from(exact(debits)).expect("small owner debits")
}

/// The COMM shares and the hold of `owner` in a funded run of `run`: every COMM fires, each
/// records the plan of `owner`, and the fold bills `owner` its COMM shares only.
async fn calibrate(store: &str, run: &str, names: &[&str], seed: &[u8]) -> (u64, u64) {
    let funded = binding(&[]);
    let played = play(store, run, seed, &funded).await;
    assert!(played.outcome.0.is_ok(), "{:?}", played.outcome.0);
    for name in names {
        assert!(
            played.space.get_data(&channel(name)).await.is_empty(),
            "a funded owner lets the COMM on {name} fire"
        );
    }
    let firings = recorded_firings(&played);
    assert_eq!(firings.len(), names.len(), "each COMM records its plan");
    let holds: Vec<u64> = firings
        .iter()
        .map(|(_, firing)| assert_owner_plan(firing))
        .collect();
    let shares = owner_debits(&played, funded.as_ref());
    assert!(shares > 0);
    (shares, holds[0])
}

/// Replay rejects the journal in the replayed evaluation, after the journal check, the trace
/// binding and the start of replay accepted it.
fn assert_rejected_in_evaluation(
    played: &Played,
    replayed: Result<Replayed, String>,
    context: &str,
) -> String {
    assert!(played.outcome.0.is_ok(), "{context}: play fails");
    let replayed = replayed
        .unwrap_or_else(|error| panic!("{context}: rejected before the evaluation: {error}"));
    assert!(
        replayed.outcome.0.is_err() || replayed.complete.is_err(),
        "{context}: replay accepted the journal"
    );
    format!("{:?} {:?}", replayed.outcome.0, replayed.complete)
}

/// Point 5 (rev1 :988, P; HoldRefusalCheckedFromRecord, control RefusalWithoutHolds; with two
/// firings FoldRemainingIncludesHolds, control HoldsNotRecorded).
///
/// The body of each sealed receive is one term signed by `owner`, so `owner` is the transferee of
/// its COMM and keeps a positive budget after the share and the hold (A5): a COMM needs
/// `share + hold + 1`.
///
/// One firing: `owner` has `share + hold`, so play refuses the COMM and keeps the send stored.
/// Replay checks the refusal with the hold of the refused tuple's plan and reproduces play; a
/// check without the hold would need `share + 1` and find the tuple fundable. With
/// `share + hold + 1`, play grants the COMM, and replay reproduces that too.
///
/// Two firings: `owner` has both shares, one hold and 1. The first COMM draws its share and its
/// hold, so the second does not fit and play refuses it. Replay checks that refusal against the
/// fold's remaining budget, which includes the first hold; without it the second COMM would fit.
#[tokio::test]
async fn hold_shortfall_refusal_checked_against_recorded_holds() {
    let (share, hold) = calibrate(HOLD_STORE, HOLD_RUN, &HOLD_NAMES, b"p5").await;
    let short = binding(&[("owner", share + hold)]);
    let refused = play(HOLD_STORE, HOLD_RUN, b"p5", &short).await;
    assert!(refused.outcome.0.is_ok(), "{:?}", refused.outcome.0);
    assert_eq!(
        values(&refused.space.get_data(&channel("p5-x")).await).len(),
        1,
        "the refused send stays stored"
    );
    assert_eq!(
        refused
            .operations
            .iter()
            .map(|row| row.refusals.len())
            .sum::<usize>(),
        1
    );
    assert!(
        recorded_firings(&refused).is_empty(),
        "a refused COMM pushes no attempt"
    );
    let replayed = replay(
        &refused,
        &refused.recording,
        Arc::clone(&refused.operations),
        &short,
        &HOLD_NAMES,
    )
    .await;
    assert_replays(&refused, replayed, &HOLD_NAMES, "the hold shortfall").await;

    let exact_binding = binding(&[("owner", share + hold + 1)]);
    let granted = play(HOLD_STORE, HOLD_RUN, b"p5", &exact_binding).await;
    assert!(granted.outcome.0.is_ok(), "{:?}", granted.outcome.0);
    assert!(
        granted.space.get_data(&channel("p5-x")).await.is_empty(),
        "the share, the hold and the positive remainder fit exactly"
    );
    assert_eq!(recorded_firings(&granted).len(), 1);
    let replayed = replay(
        &granted,
        &granted.recording,
        Arc::clone(&granted.operations),
        &exact_binding,
        &HOLD_NAMES,
    )
    .await;
    assert_replays(&granted, replayed, &HOLD_NAMES, "the exact hold").await;

    let (shares, hold) = calibrate(TWO_STORE, TWO_RUN, &TWO_NAMES, b"p5-two").await;
    let one_hold = binding(&[("owner", shares + hold + 1)]);
    let played = play(TWO_STORE, TWO_RUN, b"p5-two", &one_hold).await;
    assert!(played.outcome.0.is_ok(), "{:?}", played.outcome.0);
    let stored: usize = {
        let mut stored = 0;
        for name in TWO_NAMES {
            stored += values(&played.space.get_data(&channel(name)).await).len();
        }
        stored
    };
    assert_eq!(
        stored, 1,
        "the second COMM is refused and its send stays stored"
    );
    assert_eq!(recorded_firings(&played).len(), 1, "one COMM fires");
    assert_eq!(
        played
            .operations
            .iter()
            .map(|row| row.refusals.len())
            .sum::<usize>(),
        1
    );
    let replayed = replay(
        &played,
        &played.recording,
        Arc::clone(&played.operations),
        &one_hold,
        &TWO_NAMES,
    )
    .await;
    assert_replays(&played, replayed, &TWO_NAMES, "the refusal after a hold").await;
}

/// Point 5 (rev1 :989, NC; HoldRefusalCheckedFromRecord, the converse direction): a refusal whose
/// need, with the hold of its plan, fits the fold's remaining budget is false. The journal of a
/// refused COMM, whose owner table and binding give `owner` the share, the hold and the positive
/// remainder of A5 (`share + hold + 1`), is rejected by the refusal check.
#[tokio::test]
async fn replay_rejects_a_hold_refusal_whose_holds_fit() {
    let (share, hold) = calibrate(HOLD_STORE, HOLD_RUN, &HOLD_NAMES, b"p5").await;
    let short = binding(&[("owner", share + hold)]);
    let refused = play(HOLD_STORE, HOLD_RUN, b"p5", &short).await;
    assert!(refused.outcome.0.is_ok(), "{:?}", refused.outcome.0);
    assert_eq!(
        refused
            .operations
            .iter()
            .map(|row| row.refusals.len())
            .sum::<usize>(),
        1
    );
    let mut recording = refused.recording.clone();
    let mut entries: Vec<([u8; 32], OwnerTableEntry)> = recording.owner_table.to_vec();
    let owner = custody_of(&named("owner"));
    for (custody, entry) in &mut entries {
        if *custody == owner {
            entry.budget = U256::from_u64(share + hold + 1);
        }
    }
    recording.owner_table = entries.into();
    let fitting = binding(&[("owner", share + hold + 1)]);
    let replayed = replay(
        &refused,
        &recording,
        Arc::clone(&refused.operations),
        &fitting,
        &HOLD_NAMES,
    )
    .await;
    assert_rejected_in_evaluation(&refused, replayed, "a refusal whose hold fits");
}

/// Point 5 (rev1 :990, NC; ForgedPlanRejected, control LivePlanUnchecked; HoldsNotRecorded):
/// replay ties the firing field of each consumed COMM attempt to the plan of the live tuple. A
/// journal whose field names another bound, another price, or no plan still decodes and folds,
/// and replay rejects it with `NativeReplayError::FiringPlan`.
#[tokio::test]
async fn replay_rejects_recorded_plan_differing_from_live_plan() {
    let funded = binding(&[]);
    let played = play(HOLD_STORE, HOLD_RUN, b"p5", &funded).await;
    assert!(played.outcome.0.is_ok(), "{:?}", played.outcome.0);
    let honest = replay(
        &played,
        &played.recording,
        Arc::clone(&played.operations),
        &funded,
        &HOLD_NAMES,
    )
    .await;
    assert_replays(&played, honest, &HOLD_NAMES, "the honest plan").await;
    let firings = recorded_firings(&played);
    assert_eq!(firings.len(), 1);
    let (index, firing) = firings[0].clone();
    assert_owner_plan(&firing);
    let forgeries = [
        (
            "another bound",
            Some(RecordedFiring {
                bound: FIRING_LIMIT + 1,
                ..firing.clone()
            }),
        ),
        (
            "another price",
            Some(RecordedFiring {
                holders: Arc::from([(named("owner"), U256::from_u64(STORE_PRICE + 1))]),
                ..firing.clone()
            }),
        ),
        ("no plan", None),
    ];
    for (context, forged) in forgeries {
        let mut recording = played.recording.clone();
        let mut attempts = recording.attempts.to_vec();
        attempts[index].firing = forged;
        recording.attempts = attempts.into();
        let replayed = replay(
            &played,
            &recording,
            Arc::clone(&played.operations),
            &funded,
            &HOLD_NAMES,
        )
        .await;
        let errors = assert_rejected_in_evaluation(&played, replayed, context);
        assert!(
            errors.contains("native replay firing plan differs from the recorded firing field"),
            "{context}: {errors}"
        );
    }
}
