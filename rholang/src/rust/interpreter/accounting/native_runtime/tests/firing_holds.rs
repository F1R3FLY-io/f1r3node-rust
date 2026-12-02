//! Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; point 5): the holds of a firing at
//! candidacy in play's owner part and in the fold (rev1 :624-663, rev2 :764-768). The runs drive
//! the recorder as `owner_ledger` does, with a hand-built plan in the COMM extras: the payer holds
//! `HOLD_BOUND * HOLD_PRICE`.

use super::*;
use crate::rust::interpreter::accounting::firing::{FiringHolder, FiringPlan};
// Added by the ca-canary merge of 2026-11-28 (ruling 5 (a) of 10:32 UTC).
use crate::rust::interpreter::accounting::native_phlo_rules::NativeAttemptStage;
use crate::rust::interpreter::accounting::native_phlo_rules::OwnerFold;
use crate::rust::interpreter::accounting::native_runtime::NativeFiringUsage;

const HOLD_BOUND: u64 = 2;
const HOLD_PRICE: u64 = 5;
/// The hold of the payer: `HOLD_BOUND * HOLD_PRICE`.
const HOLD: u64 = HOLD_BOUND * HOLD_PRICE;
/// The owner share of a COMM that transfers one byte at `OWNER_PRICE`.
const COMM_SHARE: u64 = OWNER_PRICE;

fn plan(payer: &CostSignature) -> FiringPlan {
    FiringPlan {
        bound: HOLD_BOUND,
        payer: custody(payer),
        holders: Arc::from([FiringHolder {
            custody: custody(payer),
            signature: payer.clone(),
            purses: locate(payer).expect("the payer locates"),
            price: U256::from_u64(HOLD_PRICE),
        }]),
    }
}

/// A produce row whose introduction draws nothing, then a COMM of `witness` that transfers
/// `bytes` and starts the firing of `plan`. It returns the result of the COMM; a refused COMM
/// leaves the produce stored.
fn fire(
    budget: &RuntimeBudget,
    channel: &Par,
    witness: &CostAuthority,
    bytes: u64,
    plan: FiringPlan,
) -> Result<(), InterpreterError> {
    let source = Produce::create(channel, &7u8, false);
    let event = comm_event(channel, 1, &source, false);
    scope(budget, 0, || {
        let reference = RSpaceOperationSource::Produce(&source);
        let name = start_row(budget, reference, std::slice::from_ref(channel));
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
            let result = budget.reserve_comm_authority_owned(
                comm_identity(&event),
                canonical_regions(witness.regions.iter()).expect("a canonical COMM authority"),
                transfer(bytes),
                OwnerCommExtras {
                    transferee: None,
                    restorations: Vec::new(),
                    firing: Some(plan),
                },
                // Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution): no data-only mask.
                Vec::new(),
            );
            let completion = match &result {
                Ok(()) => RSpaceOperationCompletion::Matched,
                Err(InterpreterError::RSpaceError(RSpaceError::CommRefused)) => {
                    RSpaceOperationCompletion::Stored
                }
                Err(_) => RSpaceOperationCompletion::Rejected,
            };
            budget.finish_native_operation(reference, completion);
            result
        })
    })
}

/// The owner fold of the recording of `budget` under the contract of `start_run` with `limit`.
fn owner_fold(budget: &RuntimeBudget, binding: &OwnerFundingBinding, limit: u64) -> OwnerFold {
    let recording = budget
        .native_budget_recording()
        .expect("the recording is complete")
        .expect("a native run records");
    with_priced_contract(limit, [0, 0, 1, 0], OWNER_PRICE, |contract| {
        contract
            .check_budget_evidence(
                recording.session,
                Arc::clone(&recording.attempts),
                config(limit, [0, 0, 1, 0]).limits,
                Some(OwnerFoldInput {
                    binding,
                    table: binding.table().clone(),
                }),
            )
            .expect("the fold accepts the run")
            .owner()
            .expect("the fold has owner funding")
            .clone()
    })
}

/// Point 5 (rev1 :987; `FoldRemainingIncludesHolds`, Rocq `fold_remaining_with_holds_equals_play`):
/// a granted COMM that starts a firing draws its share and the payer's hold, bills only its
/// share, and records the firing field. The fold rebuilds the plan from the field, so its
/// remaining budget after the COMM includes the hold and equals play's ledger. The fold and the
/// checked journal list the firing (Point 4): its id is the COMM's event id and its payer the
/// payer's purse; with no charge in its scope it is within its bound and charged 0.
#[test]
fn fold_adds_holds_at_comm_position() {
    let budget = RuntimeBudget::new(Cost::unsafe_max());
    let payer = owner(1);
    let binding = binding(&budget, &[(payer.clone(), 100)], 4);
    start_run(&budget, &binding, 100);
    let _accounting = budget.enter_comm_accounting_scope();
    fire(
        &budget,
        &channel(1),
        &owned(&payer, b"comm"),
        1,
        plan(&payer),
    )
    .expect("the payer pays the COMM and its hold");
    let ledger = budget.native_owner_ledger().expect("an owner ledger");
    assert_eq!(
        ledger.remaining(&custody(&payer)),
        Some(U256::from_u64(100 - COMM_SHARE - HOLD))
    );
    assert_eq!(
        ledger.debits().get(&custody(&payer)),
        U256::from_u64(COMM_SHARE),
        "the hold is drawn and not billed"
    );
    let recording = budget
        .native_budget_recording()
        .expect("the recording is complete")
        .expect("a native run records");
    assert_eq!(recording.attempts.len(), 2);
    assert!(recording.attempts[1].granted);
    assert_eq!(
        recording.attempts[1].firing,
        RecordedFiring::of_plan(&plan(&payer))
    );
    assert_eq!(recording.attempts[0].firing, None);
    let fold = owner_fold(&budget, &binding, 100);
    assert_eq!(
        fold.remaining_at(&custody(&payer), 1),
        Some(U256::from_u64(100))
    );
    assert_eq!(
        fold.remaining_at(&custody(&payer), 2),
        ledger.remaining(&custody(&payer))
    );
    let started = NativeFiringUsage {
        firing_id: recording.attempts[1].observation.event_id,
        payer: vec![custody(&payer)],
        bound: HOLD_BOUND,
        charged: 0,
        exhausted: false,
    };
    assert_eq!(fold.firings(), std::slice::from_ref(&started));
    assert!(!fold.any_exhausted());
    let rows = budget
        .native_operation_recording()
        .expect("the journal is complete")
        .expect("a native run journals");
    let (firings, exhausted) = with_priced_contract(100, [0, 0, 1, 0], OWNER_PRICE, |contract| {
        let checked = contract
            .check_operation_journal_with_owners(
                recording.session,
                &recording,
                rows,
                journal_limits(),
                Some(&binding),
            )
            .expect("the journal check accepts the firing field");
        (checked.firings().to_vec(), checked.any_exhausted())
    });
    assert_eq!(
        firings,
        vec![started],
        "the journal lists the firing of the fold"
    );
    assert!(!exhausted);
}

/// Point 5 (rev1 :986, P): a COMM that the bound denies after its owner part fits carries its
/// firing field, because the fold checks the owner part of a denied attempt too. The bound counts
/// only the client part (S11), so the COMM has a client seal. A denial draws no hold.
#[test]
fn denied_comm_attempt_carries_its_plan() {
    let budget = RuntimeBudget::new(Cost::unsafe_max());
    let payer = owner(1);
    let binding = client_binding(&budget, &[(payer.clone(), 100)], 4);
    start_run(&budget, &binding, 1);
    let _accounting = budget.enter_comm_accounting_scope();
    let denied = fire(&budget, &channel(1), &client_only(b"comm"), 5, plan(&payer));
    assert!(
        matches!(
            denied,
            Err(InterpreterError::SignedLimitExhausted | InterpreterError::OutOfPhlogistonsError)
        ),
        "{denied:?}"
    );
    let recording = budget
        .native_budget_recording()
        .expect("the recording is complete")
        .expect("a native run records");
    assert_eq!(recording.attempts.len(), 2);
    assert!(!recording.attempts[1].granted);
    assert!(!recording.attempts[1].owner_refused);
    assert_eq!(
        recording.attempts[1].firing,
        RecordedFiring::of_plan(&plan(&payer))
    );
    let ledger = budget.native_owner_ledger().expect("an owner ledger");
    assert_eq!(
        ledger.remaining(&custody(&payer)),
        Some(U256::from_u64(100))
    );
    let fold = owner_fold(&budget, &binding, 1);
    assert_eq!(
        fold.remaining_at(&custody(&payer), 2),
        Some(U256::from_u64(100))
    );
    assert!(fold.firings().is_empty(), "a denied COMM starts no firing");
}

/// Point 5 (rev1 :624-663, play rule): the COMM share, the restorations and the holds allocate all
/// or nothing. A payer that covers the share but not the share and the hold refuses the COMM:
/// the refusal is recorded at the position of the next attempt, nothing is drawn, and the tuple
/// stays stored. A payer that covers both exactly is granted.
#[test]
fn hold_shortfall_refuses_the_comm_and_keeps_the_tuple() {
    let budget = RuntimeBudget::new(Cost::unsafe_max());
    let payer = owner(1);
    let short = COMM_SHARE + HOLD - 1;
    let short_binding = binding(&budget, &[(payer.clone(), short)], 4);
    start_run(&budget, &short_binding, 100);
    let _accounting = budget.enter_comm_accounting_scope();
    assert!(matches!(
        fire(
            &budget,
            &channel(1),
            &owned(&payer, b"comm"),
            1,
            plan(&payer)
        ),
        Err(InterpreterError::RSpaceError(RSpaceError::CommRefused))
    ));
    let ledger = budget.native_owner_ledger().expect("an owner ledger");
    assert_eq!(
        ledger.remaining(&custody(&payer)),
        Some(U256::from_u64(short))
    );
    let recording = budget
        .native_budget_recording()
        .expect("the recording is complete")
        .expect("a native run records");
    assert_eq!(
        recording.attempts.len(),
        1,
        "a refused COMM pushes no attempt"
    );
    let rows = budget
        .native_operation_recording()
        .expect("the journal is complete")
        .expect("a native run journals");
    assert_eq!(rows[0].refusals.len(), 1);
    assert_eq!(rows[0].refusals[0].position, 1);
    assert_eq!(rows[0].completion, RSpaceOperationCompletion::Stored);
    with_priced_contract(100, [0, 0, 1, 0], OWNER_PRICE, |contract| {
        contract
            .check_operation_journal_with_owners(
                recording.session,
                &recording,
                rows,
                journal_limits(),
                Some(&short_binding),
            )
            .expect("the journal check accepts the refusal");
    });

    let exact_budget = RuntimeBudget::new(Cost::unsafe_max());
    let exact_binding = binding(&exact_budget, &[(payer.clone(), COMM_SHARE + HOLD)], 4);
    start_run(&exact_budget, &exact_binding, 100);
    let _exact_accounting = exact_budget.enter_comm_accounting_scope();
    fire(
        &exact_budget,
        &channel(1),
        &owned(&payer, b"comm"),
        1,
        plan(&payer),
    )
    .expect("the share and the hold fit exactly");
    assert_eq!(
        exact_budget
            .native_owner_ledger()
            .expect("an owner ledger")
            .remaining(&custody(&payer)),
        Some(U256::ZERO)
    );
}

/// Added by the ca-canary merge of 2026-11-28 (ruling 5 (a) of 10:32 UTC): a plan whose holders
/// are the signatures `owner(1..=count)`, in ascending custody, paid by the first.
fn wide_plan(count: u8) -> FiringPlan {
    let mut holders: Vec<FiringHolder> = (1..=count)
        .map(|byte| {
            let signature = owner(byte);
            FiringHolder {
                custody: custody(&signature),
                purses: locate(&signature).expect("the holder locates"),
                signature,
                price: U256::from_u64(HOLD_PRICE),
            }
        })
        .collect();
    holders.sort_by_key(|holder| holder.custody);
    FiringPlan {
        bound: HOLD_BOUND,
        payer: holders[0].custody,
        holders: holders.into(),
    }
}

/// Added by the ca-canary merge of 2026-11-28 (ruling 5 (a) of 10:32 UTC; step 6; point 5, L2;
/// NativeAttemptReplay `Fits(w)`): A_t of a COMM attempt includes its firing field, and play
/// bounds the recording bytes by `field_bytes` (`EvidenceUse::limits`). A plan of more than
/// `field_bytes / 34` holders has a field longer than `field_bytes`, so play refuses the COMM
/// attempt at admission, names it, and records no field: the recorder never writes a field over
/// the decoder's bound of L2, and the record decodes under the same wire limits. A plan of one
/// holder under the same limits is admitted and recorded.
#[test]
fn firing_plan_over_field_bytes_per_34_is_refused_at_admission() {
    const FIELD: usize = 34 * 64;
    let wire = NativeRecordingWireLimits {
        wire: models::rust::phlo_wire::PhloWireLimits {
            total_bytes: 1 << 22,
            field_bytes: FIELD,
        },
        budget: config(100, [0, 0, 1, 0]).limits,
        operations: 64,
        source_entries: 1_024,
        footprint_entries: 1_024,
        footprint_bytes: 1 << 16,
        predecessor_edges: 1_024,
        total_path_segments: 1_024,
    };
    let limits = EvidenceUse::limits(
        wire,
        usize::MAX,
        usize::MAX,
        wire.budget.regions,
        crate::rust::interpreter::accounting::native_phlo_rules::NativePhloPurseLimits {
            bindings: usize::MAX,
            encoded_binding_bytes: usize::MAX,
        },
    );
    assert_eq!(limits.recording_bytes, FIELD as u64);
    let count = u8::try_from(FIELD / 34 + 1).expect("a small holder count");
    let run = |plan: FiringPlan| {
        let budget = RuntimeBudget::new(Cost::unsafe_max());
        let payer = owner(1);
        let binding = binding(&budget, &[(payer.clone(), 1_000)], 4);
        budget
            .reset_for_native_execution(
                priced_config(100, [0, 0, 1, 0], OWNER_PRICE)
                    .with_owner_funding(Arc::clone(&binding))
                    .with_evidence_limits(limits),
            )
            .expect("an idle budget starts a native run");
        let _accounting = budget.enter_comm_accounting_scope();
        let result = fire(&budget, &channel(1), &owned(&payer, b"comm"), 1, plan);
        let recording = budget
            .native_budget_recording()
            .expect("the recording is complete")
            .expect("a native run records");
        (result, recording)
    };
    let (refused, recording) = run(wide_plan(count));
    assert!(matches!(
        refused,
        Err(InterpreterError::RecordingLimitExceeded)
    ));
    assert_eq!(
        recording.limit,
        Some(RefusedEvent::Attempt {
            row: 0,
            stage: NativeAttemptStage::Comm,
        })
    );
    assert!(recording
        .attempts
        .iter()
        .all(|attempt| attempt.firing.is_none()));
    let bytes = encode_native_budget_recording(&recording, wire).expect("the record encodes");
    assert!(decode_native_budget_recording(&bytes, wire).is_ok());
    let (admitted, recording) = run(plan(&owner(1)));
    assert!(admitted.is_ok(), "{admitted:?}");
    assert!(recording.attempts.iter().any(|attempt| attempt
        .firing
        .as_ref()
        .is_some_and(|firing| firing.holders.len() == 1)));
    let bytes = encode_native_budget_recording(&recording, wire).expect("the record encodes");
    assert!(decode_native_budget_recording(&bytes, wire).is_ok());
}
