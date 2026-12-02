//! Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Points 1 to 3;
//! model NativeFiringRecord, parts Scope and Deferral): the scope flags of a firing in play's
//! recorder, the owner fold and the journal check, with an owner-funded firing. The runs drive the
//! recorder as `firing_holds` does. Row 0 is a produce and the COMM of `payer` that opens the
//! firing of `plan(payer)` as attempt `OPENER`. Deferral rows record their precharges inside the
//! scope of the firing, and run rows record their tag-3 links after it. A precharge of `n`
//! transfer bytes charges a region of `payer` at `OWNER_PRICE`: its usage is `n`, and its draw of
//! `n * OWNER_PRICE` is allocated over the hold of `payer`, `HOLD`.

use super::*;
use crate::rust::interpreter::accounting::firing::{
    self, Finished, FiringHolder, FiringPlan, FiringScope,
};
use crate::rust::interpreter::accounting::native_runtime::{
    NativeObservationLink, NativeOperationSource,
};
use crate::rust::interpreter::accounting::{precharged, scope_verdict};

/// The bound of the firings of these tests.
const BOUND: u64 = 4;
/// The hold price of the payer. It is above `OWNER_PRICE`, so a precharge can pass the bound while
/// its draw still fits the hold.
const HOLD_PRICE: u64 = 5;
/// The hold of the payer: `BOUND * HOLD_PRICE`.
const HOLD: u64 = BOUND * HOLD_PRICE;
/// The owner share of the COMM that opens the firing, which transfers one byte.
const COMM_SHARE: u64 = OWNER_PRICE;
/// A table budget that covers every charge of these tests.
const FUNDED: u64 = 1_000;
/// The attempt that opens the firing: the COMM of row 0, after the produce introduction.
const OPENER: usize = 1;
/// The bound of each run.
const LIMIT: u64 = 100;

fn plan(payer: &CostSignature) -> FiringPlan {
    FiringPlan {
        bound: BOUND,
        payer: custody(payer),
        holders: Arc::from([FiringHolder {
            custody: custody(payer),
            signature: payer.clone(),
            purses: locate(payer).expect("the payer locates"),
            price: U256::from_u64(HOLD_PRICE),
        }]),
    }
}

/// Starts a run in which `payer` has the table budget `budget`.
fn run_of(payer: &CostSignature, table_budget: u64) -> (RuntimeBudget, Arc<OwnerFundingBinding>) {
    let budget = RuntimeBudget::new(Cost::unsafe_max());
    let binding = binding(&budget, &[(payer.clone(), table_budget)], 4);
    start_run(&budget, &binding, LIMIT);
    (budget, binding)
}

/// Row 0: a produce on channel 1 whose introduction draws nothing, then the COMM of `payer` that
/// transfers one byte and opens the firing of `plan(payer)` as attempt `OPENER`. It returns the
/// scope that the reducer opens for the fired body.
fn open(budget: &RuntimeBudget, payer: &CostSignature) -> Arc<FiringScope> {
    let firing = open_at(budget, payer, 0);
    assert_eq!(
        firing.id(),
        Some(OPENER),
        "row 0 opens the firing as attempt 1"
    );
    firing
}

/// The row at the outer index `index`: a produce on channel 1 whose introduction draws nothing,
/// then the COMM of `payer` that transfers one byte and opens the firing of `plan(payer)`. It
/// returns the scope that the reducer opens for the fired body, whose id is the index of the COMM
/// attempt.
fn open_at(budget: &RuntimeBudget, payer: &CostSignature, index: usize) -> Arc<FiringScope> {
    let channel = channel(1);
    let value = 7_u8
        .checked_add(u8::try_from(index).expect("a small outer index"))
        .expect("a small produced value");
    let source = Produce::create(&channel, &value, false);
    let event = comm_event(&channel, 1, &source, false);
    scope(budget, index, || {
        let reference = RSpaceOperationSource::Produce(&source);
        let name = start_row(budget, reference, std::slice::from_ref(&channel));
        operation_context::sync_scope(name, || {
            budget
                .reserve_produce_introduction_measured(
                    produce_introduction_identity(&source),
                    &authority(1),
                    transfer(1),
                    false,
                )
                .expect("a price-0 introduction draws nothing");
            budget
                .observe_native_comm_source(&event)
                .expect("the COMM source is observed");
            budget
                .reserve_comm_authority_owned(
                    comm_identity(&event),
                    canonical_regions(owned(payer, b"comm").regions.iter())
                        .expect("a canonical COMM authority"),
                    transfer(1),
                    OwnerCommExtras {
                        transferee: None,
                        restorations: Vec::new(),
                        firing: Some(plan(payer)),
                    },
                    // Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution): no data-only mask.
                    Vec::new(),
                )
                .expect("the payer pays the COMM and its hold");
            budget.finish_native_operation(reference, RSpaceOperationCompletion::Matched);
        })
    });
    let attempt = budget
        .native_budget_recording()
        .expect("the recording is valid")
        .expect("a native run records")
        .attempts
        .len()
        .checked_sub(1)
        .expect("the COMM is recorded");
    Arc::new(FiringScope::opened_by(plan(payer), attempt))
}

/// A deferral row and what its precharge gave: the result of the introduction and whether the
/// firing scope rejected it after the bound granted it (`scope_verdict`).
struct Deferral {
    row: usize,
    precharge: Result<(), InterpreterError>,
    rejected: bool,
}

/// The deferral row at the outer index `index` of `source`, inside `firing`. Its precharge charges
/// `bytes` with `authority`. The row completes as `observe_deferral` completes it: `Deferred` with
/// the firing of the scope when the introduction is granted, `Rejected` otherwise.
fn defer(
    budget: &RuntimeBudget,
    firing: &Arc<FiringScope>,
    index: usize,
    source: &Produce,
    authority: &CostAuthority,
    bytes: u64,
) -> Deferral {
    let opener = firing
        .id()
        .expect("the firing of a recorded COMM has an id");
    let reference = RSpaceOperationSource::Produce(source);
    let recorded = scope_verdict(async {
        scope(budget, index, || {
            let (name, row) = budget
                .start_native_deferral(reference)
                .expect("native deferral start")
                .0
                .expect("native accounting names each deferral row");
            operation_context::sync_scope(name, || {
                let precharge = budget.reserve_produce_introduction_measured(
                    produce_introduction_identity(source),
                    authority,
                    transfer(bytes),
                    source.persistent,
                );
                let completion = match precharge {
                    Ok(()) => RSpaceOperationCompletion::Deferred { firing: opener },
                    Err(_) => RSpaceOperationCompletion::Rejected,
                };
                budget.finish_native_operation(reference, completion);
                (row, precharge)
            })
        })
    });
    let ((row, precharge), rejected) = firing::scope(Arc::clone(firing), recorded)
        .now_or_never()
        .expect("the deferral row completes at once");
    Deferral {
        row,
        precharge,
        rejected,
    }
}

/// The run row at the outer index `index` of the deferred produce `source` on channel 2, after its
/// firing: its introduction names the deferral row `deferral` (tag 3), and it stores its datum.
fn run_deferred(
    budget: &RuntimeBudget,
    deferral: usize,
    index: usize,
    source: &Produce,
    authority: &CostAuthority,
) {
    precharged(deferral, async {
        produce_operation_with(budget, index, source, &channel(2), authority, 1)
    })
    .now_or_never()
    .expect("the run completes at once")
    .expect("the run stores its datum");
}

fn recorded(budget: &RuntimeBudget) -> (NativeBudgetRecording, Arc<[NativeOperationRecord]>) {
    let recording = budget
        .native_budget_recording()
        .expect("the recording is complete")
        .expect("a native run records");
    let rows = budget
        .native_operation_recording()
        .expect("the journal is complete")
        .expect("a native run journals");
    (recording, rows)
}

fn check_journal(
    recording: &NativeBudgetRecording,
    rows: Arc<[NativeOperationRecord]>,
    binding: &OwnerFundingBinding,
) -> Result<CheckedNativeOperationJournal, NativeOperationJournalError> {
    with_priced_contract(LIMIT, [0, 0, 1, 0], OWNER_PRICE, |contract| {
        contract.check_operation_journal_with_owners(
            recording.session,
            recording,
            rows,
            journal_limits(),
            Some(binding),
        )
    })
}

/// The firings of a checked journal: each one's charge and whether it is exhausted.
fn firings(checked: &CheckedNativeOperationJournal) -> Vec<(u64, bool)> {
    checked
        .firings()
        .iter()
        .map(|firing| (firing.charged, firing.exhausted))
        .collect()
}

/// What the fold bills the purse of `payer`.
fn billed(checked: &CheckedNativeOperationJournal, payer: &CostSignature) -> U256 {
    checked
        .budget_evidence()
        .owner()
        .expect("the fold has owner funding")
        .ledger()
        .debits()
        .get(&custody(payer))
}

fn wire_limits() -> NativeRecordingWireLimits {
    NativeRecordingWireLimits {
        wire: models::rust::phlo_wire::PhloWireLimits {
            total_bytes: 1 << 22,
            field_bytes: 1 << 16,
        },
        budget: config(LIMIT, [0, 0, 1, 0]).limits,
        operations: 64,
        source_entries: 1_024,
        footprint_entries: 1_024,
        footprint_bytes: 1 << 16,
        predecessor_edges: 1_024,
        total_path_segments: 1_024,
    }
}

/// A firing that ends within its bound: the deferral row of a produce of 2 bytes (row 1, attempt
/// 2) and its run row (row 2).
fn within_run() -> (
    NativeBudgetRecording,
    Arc<[NativeOperationRecord]>,
    Arc<OwnerFundingBinding>,
) {
    let payer = owner(1);
    let (budget, binding) = run_of(&payer, FUNDED);
    let _accounting = budget.enter_comm_accounting_scope();
    let firing = open(&budget, &payer);
    let source = Produce::create(&channel(2), &3u8, false);
    let authority = owned(&payer, b"deferred");
    let deferral = defer(&budget, &firing, 1, &source, &authority, 2);
    deferral.precharge.expect("the bound grants the precharge");
    assert!(!deferral.rejected, "the scope accepts the precharge");
    assert!(matches!(firing.finish(), Finished::Within { used: 2, .. }));
    run_deferred(&budget, deferral.row, 2, &source, &authority);
    let (recording, rows) = recorded(&budget);
    (recording, rows, binding)
}

/// A firing that ends exhausted: the deferral rows of a produce of 5 bytes (row 1, attempt 2),
/// whose usage passes the bound 4 while its draw of 15 fits the hold of 20, and of a produce of 1
/// byte (row 2, attempt 3). It returns the run, the payer and the two deferral results.
fn exhausted_run() -> (
    RuntimeBudget,
    Arc<OwnerFundingBinding>,
    CostSignature,
    [Deferral; 2],
) {
    let payer = owner(1);
    let (budget, binding) = run_of(&payer, FUNDED);
    let deferrals = {
        let _accounting = budget.enter_comm_accounting_scope();
        let firing = open(&budget, &payer);
        let first = defer(
            &budget,
            &firing,
            1,
            &Produce::create(&channel(2), &3u8, false),
            &owned(&payer, b"first"),
            5,
        );
        let second = defer(
            &budget,
            &firing,
            2,
            &Produce::create(&channel(2), &4u8, false),
            &owned(&payer, b"second"),
            1,
        );
        assert!(matches!(firing.finish(), Finished::Exhausted {
            bound: BOUND,
            ..
        }));
        [first, second]
    };
    (budget, binding, payer, deferrals)
}

/// `PrechargedOnce` (Rocq `precharged_link_charges_once`; recording-format revision 2, Point 2
/// (a) and (c)), with an owner-funded firing: the precharge of a deferred produce is the one
/// charge of its introduction. It is recorded granted with the scope flag of its firing, and the
/// scope accepts it. The run row after the firing names the deferral row (tag 3) and pushes no
/// attempt. The fold charges the firing the usage of the precharge once, and bills the payer the
/// COMM share and the draw of the precharge once; the hold is drawn and not billed.
#[test]
fn run_row_precharged_link_charges_once() {
    let (recording, rows, binding) = within_run();
    assert_eq!(recording.attempts.len(), 3, "the run row pushes no attempt");
    assert!(recording.attempts[2].granted);
    assert_eq!(recording.attempts[2].scope, Some(OPENER));
    assert_eq!(
        rows[1].introduction,
        Some(NativeObservationLink::Attempt(2))
    );
    assert_eq!(rows[1].completion, RSpaceOperationCompletion::Deferred {
        firing: OPENER
    });
    assert_eq!(
        rows[2].introduction,
        Some(NativeObservationLink::Precharged(1))
    );
    let checked = check_journal(&recording, rows, &binding).expect("the journal check accepts");
    assert_eq!(
        firings(&checked),
        vec![(2, false)],
        "the firing is charged once"
    );
    assert_eq!(
        billed(&checked, &owner(1)),
        U256::from_u64(COMM_SHARE + 2 * OWNER_PRICE),
        "the payer is billed the COMM share and the precharge once"
    );
}

/// Revision 1 Point 1 (a), revision 2 Point 1 (a) (`ScopeVerdictsFollowed`): an in-scope charge is
/// recorded before the scope decides. The run's bound grants the precharge of 5 bytes, the
/// recorder records it granted with the scope flag, its deferral row completes `Deferred`, and
/// then the scope rejects it, which exhausts the firing; the caller sees the rejection. The next
/// precharge in the exhausted firing is recorded and rejected too (sticky). The fold gives the
/// same verdicts: both steps are rejected, the firing is exhausted and charged its bound, and the
/// payer is billed the COMM share and its hold (bound times price).
#[test]
fn in_scope_charge_is_recorded_before_the_scope_decides() {
    let (budget, binding, payer, deferrals) = exhausted_run();
    for deferral in &deferrals {
        assert!(deferral.precharge.is_ok(), "{:?}", deferral.precharge);
        assert!(deferral.rejected, "the scope rejects the precharge");
    }
    let (recording, rows) = recorded(&budget);
    for (attempt, row) in [(2, 1), (3, 2)] {
        assert!(recording.attempts[attempt].granted, "attempt {attempt}");
        assert_eq!(recording.attempts[attempt].scope, Some(OPENER));
        assert_eq!(rows[row].completion, RSpaceOperationCompletion::Deferred {
            firing: OPENER
        });
    }
    let checked = check_journal(&recording, rows, &binding)
        .expect("the journal check accepts the exhausted firing");
    let fold = checked
        .budget_evidence()
        .owner()
        .expect("the fold has owner funding");
    for attempt in [2, 3] {
        assert!(
            fold.scope_step(attempt)
                .is_some_and(|step| step.firing == OPENER && !step.accepted),
            "attempt {attempt}: {:?}",
            fold.scope_step(attempt)
        );
    }
    assert_eq!(firings(&checked), vec![(BOUND, true)]);
    assert!(checked.any_exhausted());
    assert_eq!(billed(&checked, &payer), U256::from_u64(COMM_SHARE + HOLD));
}

/// Revision 2 Point 1 (b) and R3-4: a charge with a scope flag that owner purses pay is allocated
/// over the holds of its firing and never over the run ledger. The table budget of the payer is
/// the COMM share and the hold exactly, so its run ledger has nothing left after the COMM. A
/// precharge inside the firing draws 6 of the hold and is granted, and the fold accepts it as a
/// step of the firing, also after a round trip of the recording through its wire form (ruling 3
/// of 10:32 UTC: a decoded flag folds as a flag). Control: the same charge outside the firing is
/// refused by the owner, because the run ledger has nothing left.
#[test]
fn fold_routes_in_scope_charges_to_the_hold_view() {
    let payer = owner(1);
    let (budget, binding) = run_of(&payer, COMM_SHARE + HOLD);
    let _accounting = budget.enter_comm_accounting_scope();
    let firing = open(&budget, &payer);
    assert_eq!(
        budget
            .native_owner_ledger()
            .expect("an owner ledger")
            .remaining(&custody(&payer)),
        Some(U256::ZERO)
    );
    let source = Produce::create(&channel(2), &3u8, false);
    let authority = owned(&payer, b"deferred");
    let deferral = defer(&budget, &firing, 1, &source, &authority, 2);
    deferral.precharge.expect("the hold pays the precharge");
    assert!(!deferral.rejected);
    assert!(matches!(firing.finish(), Finished::Within { used: 2, .. }));
    run_deferred(&budget, deferral.row, 2, &source, &authority);
    let outside = produce_operation(
        &budget,
        3,
        &Produce::create(&channel(3), &5u8, false),
        &channel(3),
        &payer,
        2,
    );
    assert!(
        matches!(
            outside,
            Err(InterpreterError::RSpaceError(
                RSpaceError::IntroductionRefused
            ))
        ),
        "{outside:?}"
    );
    let (recording, rows) = recorded(&budget);
    assert_eq!(recording.attempts[2].scope, Some(OPENER));
    assert!(recording.attempts[3].owner_refused);
    assert_eq!(recording.attempts[3].scope, None);
    let checked = check_journal(&recording, rows, &binding).expect("the journal check accepts");
    let step = checked
        .budget_evidence()
        .owner()
        .expect("the fold has owner funding")
        .scope_step(2)
        .cloned()
        .expect("the precharge is a step of the firing");
    assert!(
        step.accepted && step.firing == OPENER && step.usage == 2,
        "{step:?}"
    );
    assert_eq!(firings(&checked), vec![(2, false)]);
    let limits = wire_limits();
    let bytes = encode_native_budget_recording(&recording, limits).expect("the recording encodes");
    let decoded = decode_native_budget_recording(&bytes, limits).expect("the recording decodes");
    assert_eq!(decoded.attempts[2].scope, Some(OPENER));
    let fold = with_priced_contract(LIMIT, [0, 0, 1, 0], OWNER_PRICE, |contract| {
        contract
            .check_budget_evidence(
                decoded.session,
                Arc::clone(&decoded.attempts),
                config(LIMIT, [0, 0, 1, 0]).limits,
                Some(OwnerFoldInput {
                    binding: &binding,
                    table: binding.table().clone(),
                }),
            )
            .expect("the fold accepts the decoded recording")
            .owner()
            .expect("the fold has owner funding")
            .clone()
    });
    assert_eq!(fold.scope_step(2), Some(&step));
    assert_eq!(fold.firings(), checked.firings());
}

/// Revision 2 Point 2 (a) and (d) (`DeferralPrechargeEncodable`): the precharge of a deferral row
/// carries the scope flag of the row's firing. The same record with the flag dropped folds the
/// precharge onto the run ledger, and the journal check rejects the deferral row.
#[test]
fn journal_rejects_a_precharge_without_the_flag_of_its_firing() {
    let (recording, rows, binding) = within_run();
    let mut unflagged = recording.clone();
    let mut attempts = unflagged.attempts.to_vec();
    attempts[2].scope = None;
    unflagged.attempts = attempts.into();
    assert!(matches!(
        check_journal(&unflagged, rows, &binding),
        Err(NativeOperationJournalError::Deferral)
    ));
}

/// Revision 2 Point 2 (f) (`DeferredRunsMatchVerdict`; revision 1 `RunAfterExhaustionUnsafe`): an
/// exhausted firing drops its deferred operations, so its record has no run row, and the journal
/// check accepts it. A run row for a deferral row of the exhausted firing is rejected.
#[test]
fn journal_rejects_a_run_row_for_an_exhausted_firing() {
    let (budget, binding, payer, deferrals) = exhausted_run();
    let (recording, rows) = recorded(&budget);
    assert!(check_journal(&recording, rows, &binding).is_ok());
    let _accounting = budget.enter_comm_accounting_scope();
    run_deferred(
        &budget,
        deferrals[0].row,
        3,
        &Produce::create(&channel(2), &3u8, false),
        &owned(&payer, b"first"),
    );
    let (recording, rows) = recorded(&budget);
    assert_eq!(
        rows[3].introduction,
        Some(NativeObservationLink::Precharged(1))
    );
    assert!(matches!(
        check_journal(&recording, rows, &binding),
        Err(NativeOperationJournalError::Deferral)
    ));
}

/// Revision 2 Point 2 (d) and (f) (S1): under `limit` None, an accepted precharge of a firing that
/// ends within its bound has exactly one run row. The record without the run row is rejected;
/// `run_row_precharged_link_charges_once` is the control.
#[test]
fn journal_rejects_a_missing_run_row_for_a_within_firing() {
    let (recording, rows, binding) = within_run();
    assert_eq!(recording.limit, None);
    let without_run: Arc<[NativeOperationRecord]> = rows[..2].to_vec().into();
    assert!(matches!(
        check_journal(&recording, without_run, &binding),
        Err(NativeOperationJournalError::Deferral)
    ));
}

/// `RunRowTiedToItsDeferral` (S4), control `AcceptedAttemptTie`: one run row per deferral row. A
/// later produce row on the channel of the deferred produce that also names the deferral row
/// (tag 3, with the deferred source) is rejected.
#[test]
fn two_run_rows_for_one_deferral_are_rejected() {
    let payer = owner(1);
    let (budget, binding) = run_of(&payer, FUNDED);
    let _accounting = budget.enter_comm_accounting_scope();
    let firing = open(&budget, &payer);
    let source = Produce::create(&channel(2), &3u8, false);
    let authority = owned(&payer, b"deferred");
    let deferral = defer(&budget, &firing, 1, &source, &authority, 2);
    deferral.precharge.expect("the bound grants the precharge");
    assert!(matches!(firing.finish(), Finished::Within { .. }));
    run_deferred(&budget, deferral.row, 2, &source, &authority);
    produce_operation(
        &budget,
        3,
        &Produce::create(&channel(2), &9u8, false),
        &channel(2),
        &payer,
        1,
    )
    .expect("a later produce stores its datum");
    let (recording, rows) = recorded(&budget);
    assert!(check_journal(&recording, Arc::clone(&rows), &binding).is_ok());
    let mut second = rows.to_vec();
    second[3].introduction = Some(NativeObservationLink::Precharged(1));
    second[3].source = second[1].source.clone();
    assert!(matches!(
        check_journal(&recording, second.into(), &binding),
        Err(NativeOperationJournalError::Deferral)
    ));
}

/// `RunRowTiedToItsDeferral` (S4): a tag-3 link names an earlier row that completed `Deferred`,
/// with the same source, and the run row itself does not complete `Deferred`.
#[test]
fn run_row_naming_a_non_deferral_row_is_rejected() {
    let (recording, rows, binding) = within_run();
    let mut opener_named = rows.to_vec();
    opener_named[2].introduction = Some(NativeObservationLink::Precharged(0));
    assert!(matches!(
        check_journal(&recording, opener_named.into(), &binding),
        Err(NativeOperationJournalError::Deferral)
    ));
    let other = Produce::create(&channel(2), &9u8, false);
    let mut other_source = rows.to_vec();
    other_source[2].source = NativeOperationSource::capture(RSpaceOperationSource::Produce(&other))
        .expect("a produce source");
    assert!(matches!(
        check_journal(&recording, other_source.into(), &binding),
        Err(NativeOperationJournalError::Deferral)
    ));
    let mut deferred_run = rows.to_vec();
    deferred_run[2].completion = RSpaceOperationCompletion::Deferred { firing: OPENER };
    deferred_run[2].footprint = Arc::from([]);
    assert!(check_journal(&recording, deferred_run.into(), &binding).is_err());
}

/// `DeferralPrechargeEncodable` (S3): the firing of a deferral row is a granted COMM attempt before
/// its precharge, and the row has no footprint.
#[test]
fn deferral_row_names_an_earlier_granted_comm_attempt() {
    let (recording, rows, binding) = within_run();
    for firing in [0, 2] {
        let mut changed = rows.to_vec();
        changed[1].completion = RSpaceOperationCompletion::Deferred { firing };
        assert!(
            matches!(
                check_journal(&recording, changed.into(), &binding),
                Err(NativeOperationJournalError::Deferral)
            ),
            "firing {firing}"
        );
    }
    let mut denied = recording.clone();
    let mut attempts = denied.attempts.to_vec();
    attempts[OPENER].granted = false;
    denied.attempts = attempts.into();
    let mut opener_denied = rows.to_vec();
    opener_denied[0].completion = RSpaceOperationCompletion::Rejected;
    assert!(check_journal(&denied, opener_denied.into(), &binding).is_err());
    let mut footprint = rows.to_vec();
    footprint[1].footprint = rows[2].footprint.clone();
    assert!(matches!(
        check_journal(&recording, footprint.into(), &binding),
        Err(NativeOperationJournalError::Deferral)
    ));
}

/// Revision 2 Point 2 (a) and (c): a persistent identity that is already introduced is precharged
/// by a Retry, which records no scope flag. The Retry is accepted when its firing ends within its
/// bound, and then its run row is required and accepted. In a firing that ends exhausted (a second
/// precharge passes the bound), the Retry is not accepted: the record without its run row is
/// accepted, and a run row for it is rejected.
#[test]
fn retry_precharge_is_accepted_when_its_firing_is_within() {
    let payer = owner(1);
    let persistent = Produce::create(&channel(2), &3u8, true);
    let authority = owned(&payer, b"persistent");
    for exhausted in [false, true] {
        let (budget, binding) = run_of(&payer, FUNDED);
        let _accounting = budget.enter_comm_accounting_scope();
        let firing = open(&budget, &payer);
        produce_operation_with(&budget, 1, &persistent, &channel(2), &authority, 2)
            .expect("the persistent produce stores its datum");
        let retry = defer(&budget, &firing, 2, &persistent, &authority, 2);
        retry.precharge.expect("a retry is granted");
        assert!(!retry.rejected, "a retry takes no scope step");
        if exhausted {
            let over = defer(
                &budget,
                &firing,
                3,
                &Produce::create(&channel(2), &4u8, false),
                &owned(&payer, b"over"),
                5,
            );
            assert!(over.rejected, "the precharge of 5 passes the bound");
        }
        let (recording, rows) = recorded(&budget);
        assert_eq!(rows[2].introduction, Some(NativeObservationLink::Retry(0)));
        assert_eq!(rows[2].completion, RSpaceOperationCompletion::Deferred {
            firing: OPENER
        });
        assert_eq!(recording.retries[0].accepted_attempt, 2);
        match exhausted {
            false => {
                assert!(matches!(firing.finish(), Finished::Within { .. }));
                assert!(matches!(
                    check_journal(&recording, Arc::clone(&rows), &binding),
                    Err(NativeOperationJournalError::Deferral)
                ));
                run_deferred(&budget, retry.row, 3, &persistent, &authority);
                let (recording, rows) = recorded(&budget);
                assert_eq!(
                    rows[3].introduction,
                    Some(NativeObservationLink::Precharged(2))
                );
                let checked =
                    check_journal(&recording, rows, &binding).expect("the journal check accepts");
                assert_eq!(firings(&checked), vec![(0, false)]);
            }
            true => {
                assert!(matches!(firing.finish(), Finished::Exhausted { .. }));
                let checked = check_journal(&recording, rows, &binding)
                    .expect("the journal check accepts the exhausted firing");
                assert_eq!(firings(&checked), vec![(BOUND, true)]);
                run_deferred(&budget, retry.row, 4, &persistent, &authority);
                let (recording, rows) = recorded(&budget);
                assert!(matches!(
                    check_journal(&recording, rows, &binding),
                    Err(NativeOperationJournalError::Deferral)
                ));
            }
        }
    }
}

/// Revision 1 Point 1 (c) (`LiveScopeVerdictUnsafe`), revision 2 Point 1 (c): at the finish of a
/// firing, native replay requires the live verdict to equal the fold's verdict for the firing. A
/// replay budget bound to the fold's verdicts accepts equal verdicts, and a different verdict or a
/// firing that the fold does not list is a mismatch, which the budget keeps for the end of the
/// replay (`NativeReplayError::FiringVerdict`). A firing without an attempt (the close) and a play
/// budget check nothing.
#[test]
fn live_scope_verdict_mismatch_differs() {
    let play = RuntimeBudget::new(Cost::unsafe_max());
    play.reset_for_native_execution(config(LIMIT, [0, 0, 1, 0]))
        .expect("native execution starts");
    assert!(play.check_firing_verdict(Some(OPENER), true).is_ok());
    let replay = RuntimeBudget::new(Cost::unsafe_max());
    replay
        .reset_for_native_execution(config(LIMIT, [0, 0, 1, 0]))
        .expect("native execution starts");
    let verdicts = Arc::new(ReplayFiringVerdicts::new(
        [(OPENER, false), (4, true)].into_iter().collect(),
    ));
    replay
        .bind_firing_verdicts(Arc::clone(&verdicts))
        .expect("a native replay binds the verdicts");
    assert!(replay.check_firing_verdict(Some(OPENER), false).is_ok());
    assert!(replay.check_firing_verdict(Some(4), true).is_ok());
    assert!(replay.check_firing_verdict(None, true).is_ok());
    assert!(!verdicts.mismatch());
    assert!(replay.check_firing_verdict(Some(OPENER), true).is_err());
    assert!(verdicts.mismatch());
    let unlisted = Arc::new(ReplayFiringVerdicts::new(
        [(OPENER, false)].into_iter().collect(),
    ));
    replay
        .bind_firing_verdicts(Arc::clone(&unlisted))
        .expect("a native replay binds the verdicts");
    assert!(replay.check_firing_verdict(Some(7), false).is_err());
    assert!(unlisted.mismatch());
}

/// Revision 2 Point 2 (c) and S4 (`RunRowTiedToItsDeferral`): two firings defer one persistent
/// identity. The identity is already introduced, so each deferral row is precharged by a Retry,
/// and both Retries name the identity's one accepted attempt. Each run row is tied to its own
/// deferral row by its tag-3 index, not through that attempt, so the record with one run row per
/// deferral row is accepted. A record whose second run row names the first deferral row is
/// rejected: that row has two run rows, and the second deferral row has none.
#[test]
fn persistent_identity_deferred_twice_ties_run_rows_by_tag_3() {
    let payer = owner(1);
    let persistent = Produce::create(&channel(2), &3u8, true);
    let authority = owned(&payer, b"persistent");
    let (budget, binding) = run_of(&payer, FUNDED);
    let _accounting = budget.enter_comm_accounting_scope();
    let first = open(&budget, &payer);
    produce_operation_with(&budget, 1, &persistent, &channel(2), &authority, 2)
        .expect("the persistent produce stores its datum");
    let first_deferral = defer(&budget, &first, 2, &persistent, &authority, 2);
    first_deferral.precharge.expect("a retry is granted");
    assert!(matches!(first.finish(), Finished::Within { .. }));
    run_deferred(&budget, first_deferral.row, 3, &persistent, &authority);
    let second = open_at(&budget, &payer, 4);
    let second_opener = second.id().expect("the second firing has an id");
    let second_deferral = defer(&budget, &second, 5, &persistent, &authority, 2);
    second_deferral.precharge.expect("a retry is granted");
    assert!(matches!(second.finish(), Finished::Within { .. }));
    run_deferred(&budget, second_deferral.row, 6, &persistent, &authority);
    let (recording, rows) = recorded(&budget);
    assert_eq!((first_deferral.row, second_deferral.row), (2, 5));
    assert_eq!(rows[2].introduction, Some(NativeObservationLink::Retry(0)));
    assert_eq!(rows[5].introduction, Some(NativeObservationLink::Retry(1)));
    assert_eq!(
        recording.retries[0].accepted_attempt, recording.retries[1].accepted_attempt,
        "both deferral rows name the identity's one accepted attempt"
    );
    assert_eq!(rows[2].completion, RSpaceOperationCompletion::Deferred {
        firing: OPENER
    });
    assert_eq!(rows[5].completion, RSpaceOperationCompletion::Deferred {
        firing: second_opener
    });
    assert_eq!(
        rows[3].introduction,
        Some(NativeObservationLink::Precharged(2))
    );
    assert_eq!(
        rows[6].introduction,
        Some(NativeObservationLink::Precharged(5))
    );
    let checked = check_journal(&recording, Arc::clone(&rows), &binding)
        .expect("the journal check accepts one run row per deferral row");
    assert_eq!(firings(&checked), vec![(0, false), (0, false)]);
    let mut same = rows.to_vec();
    same[6].introduction = Some(NativeObservationLink::Precharged(2));
    assert!(matches!(
        check_journal(&recording, same.into(), &binding),
        Err(NativeOperationJournalError::Deferral)
    ));
}

/// Added by the ca-canary merge of 2026-11-30 (R-17, arbitration verdict B'', change 3): the
/// two-leaf payer of the compound probe, the sorted compound of `owner(1)` and `owner(2)`.
fn compound_payer() -> CostSignature {
    authority::compound_cost_signatures(&owner(1), &owner(2)).expect("a two-leaf compound")
}

/// Added by the ca-canary merge of 2026-11-30 (R-17, arbitration verdict B'', change 3): the
/// locator of the compound probe. A compound has its lane vault and one atom purse for each
/// element, as casper `purse_of` gives; any other signature is `locate`'s one purse.
fn compound_locate(signature: &CostSignature) -> Option<OwnerPurseSet> {
    let canonical = authority::canonical_cost_signature(signature).ok()?;
    match canonical.value.as_ref()? {
        models::rhoapi::cost_signature::Value::Compound(compound) => {
            let mut atoms = Vec::with_capacity(compound.elements.len());
            for element in compound.elements.iter() {
                atoms.push(OwnerPurse {
                    custody: custody(element),
                    signature: element.clone(),
                });
            }
            Some(OwnerPurseSet::Compound {
                vault: OwnerPurse {
                    custody: custody(&canonical),
                    signature: canonical,
                },
                atoms: atoms.into(),
            })
        }
        _ => locate(&canonical),
    }
}

/// Added by the ca-canary merge of 2026-11-30 (R-17, arbitration verdict B'', change 3): the
/// firing plan of the compound payer: one holder, the purse set of the payer, at `HOLD_PRICE`.
fn compound_plan(payer: &CostSignature) -> FiringPlan {
    let purses = compound_locate(payer).expect("the compound payer locates");
    let key = firing::purse_set_key(&purses);
    FiringPlan {
        bound: BOUND,
        payer: key,
        holders: Arc::from([FiringHolder {
            custody: key,
            signature: payer.clone(),
            purses,
            price: U256::from_u64(HOLD_PRICE),
        }]),
    }
}

/// Added by the ca-canary merge of 2026-11-30 (R-17, arbitration verdict B'', change 3): a run in
/// which each atom of the compound payer has the table budget `FUNDED`. The vault is not listed
/// and the table has no room, so the atoms pay under Rule 2.
fn compound_run() -> (RuntimeBudget, Arc<OwnerFundingBinding>) {
    let budget = RuntimeBudget::new(Cost::unsafe_max());
    let mut entries: Vec<([u8; 32], OwnerTableEntry)> = [owner(1), owner(2)]
        .iter()
        .map(|atom| {
            (custody(atom), OwnerTableEntry {
                budget: U256::from_u64(FUNDED),
                funded: false,
            })
        })
        .collect();
    entries.sort_by_key(|(custody, _)| *custody);
    let table = OwnerTable::new(entries, 2).expect("ascending custody within the room");
    let binding = Arc::new(OwnerFundingBinding::new(
        [budget.signature().lane_hash()].into_iter().collect(),
        compound_locate,
        table,
    ));
    start_run(&budget, &binding, LIMIT);
    (budget, binding)
}

/// Added by the ca-canary merge of 2026-11-30 (R-17, arbitration verdict B'', change 3): row 0 of
/// the compound probe, `open_at` with the compound payer: the COMM of the payer transfers one byte
/// and opens the firing of `compound_plan(payer)`.
fn open_compound(budget: &RuntimeBudget, payer: &CostSignature) -> Arc<FiringScope> {
    let channel = channel(1);
    let source = Produce::create(&channel, &7u8, false);
    let event = comm_event(&channel, 1, &source, false);
    scope(budget, 0, || {
        let reference = RSpaceOperationSource::Produce(&source);
        let name = start_row(budget, reference, std::slice::from_ref(&channel));
        operation_context::sync_scope(name, || {
            budget
                .reserve_produce_introduction_measured(
                    produce_introduction_identity(&source),
                    &authority(1),
                    transfer(1),
                    false,
                )
                .expect("a price-0 introduction draws nothing");
            budget
                .observe_native_comm_source(&event)
                .expect("the COMM source is observed");
            budget
                .reserve_comm_authority_owned(
                    comm_identity(&event),
                    canonical_regions(owned(payer, b"comm").regions.iter())
                        .expect("a canonical COMM authority"),
                    transfer(1),
                    OwnerCommExtras {
                        transferee: None,
                        restorations: Vec::new(),
                        firing: Some(compound_plan(payer)),
                    },
                    Vec::new(),
                )
                .expect("the atoms pay the COMM and their holds");
            budget.finish_native_operation(reference, RSpaceOperationCompletion::Matched);
        })
    });
    let attempt = budget
        .native_budget_recording()
        .expect("the recording is valid")
        .expect("a native run records")
        .attempts
        .len()
        .checked_sub(1)
        .expect("the COMM is recorded");
    Arc::new(FiringScope::opened_by(compound_plan(payer), attempt))
}

/// Added by the ca-canary merge of 2026-11-30 (R-17, arbitration verdict B'', change 3): a firing
/// of the bound 4 under a two-leaf seal does the work 3 within its bound. Each atom pays the full
/// charge (F:296), the seal bounds the work of each firing by its bound (F:365), and each atom
/// holds the whole bound at the hold price (F:368, DR-140 item 7). The COMM share of each atom is
/// `OWNER_PRICE` and its hold `HOLD`; the precharge of 3 bytes counts 3 against the bound and draws
/// `3 * OWNER_PRICE` from each atom. Before the change the firing counted the work once for each
/// leaf, 6, and was exhausted, and each atom held half the bound.
#[test]
fn a_two_leaf_firing_counts_its_work_once_against_its_bound() {
    let payer = compound_payer();
    let (budget, _binding) = compound_run();
    let _accounting = budget.enter_comm_accounting_scope();
    let firing = open_compound(&budget, &payer);
    let ledger = budget.native_owner_ledger().expect("an owner ledger");
    for atom in [owner(1), owner(2)] {
        assert_eq!(
            ledger.remaining(&custody(&atom)),
            Some(U256::from_u64(FUNDED - COMM_SHARE - HOLD)),
            "each atom pays its COMM share and holds the whole bound"
        );
    }
    let source = Produce::create(&channel(2), &3u8, false);
    let deferral = defer(&budget, &firing, 1, &source, &owned(&payer, b"deferred"), 3);
    deferral.precharge.expect("the bound grants the precharge");
    assert!(!deferral.rejected, "the work 3 is within the bound 4");
    match firing.finish() {
        Finished::Within { used, draws, .. } => {
            assert_eq!(used, 3, "the firing counts its work once");
            let mut drawn: Vec<_> = draws
                .iter()
                .map(|draw| (draw.custody, draw.amount))
                .collect();
            drawn.sort();
            let mut expected: Vec<_> = [owner(1), owner(2)]
                .iter()
                .map(|atom| (custody(atom), U256::from_u64(3 * OWNER_PRICE)))
                .collect();
            expected.sort();
            assert_eq!(drawn, expected, "each atom pays the full charge");
        }
        Finished::Exhausted { .. } => panic!("the work 3 exhausted the bound 4"),
    }
}
