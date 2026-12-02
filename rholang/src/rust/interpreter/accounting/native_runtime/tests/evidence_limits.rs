// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the play tests of the
// evidence limits (step5-design row 21; recording format F3, F5, F7), bound to lane K's model 6.1
// (NativeAttemptReplay).
use std::collections::{BTreeSet, HashMap};

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use futures::FutureExt;
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::{
    cost_signature, CostSignature, CostSignatureCompound, Expr, ListParWithRandom, Par,
    TaggedContinuation,
};
use models::rust::phlo_wire::PhloWireLimits;
use proptest::prelude::*;
use prost::Message;
use rspace_plus_plus::rspace::errors::RSpaceError;
use rspace_plus_plus::rspace::operation_context::{self, OperationOrder};
use rspace_plus_plus::rspace::rspace_interface::{
    CommParticipant, RSpaceOperationCompletion, RSpaceOperationSource,
};
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
use rspace_plus_plus::rspace::trace::event::{Consume, Produce, COMM};

use super::*;
use crate::rust::interpreter::accounting::authority::{self, canonical_regions};
use crate::rust::interpreter::accounting::byte_receipts::ByteObservation;
use crate::rust::interpreter::accounting::economic_failure::{
    classify_errors, EvaluationFailureSummary,
};
use crate::rust::interpreter::accounting::native_phlo_rules::{
    NativeAttemptStage, NativeBoundSource, NativeBudgetTraceLimits, NativePhloPurseLimits,
    NativePhloRegionLimits,
};
use crate::rust::interpreter::accounting::native_runtime::{
    comm_source_bound, comm_source_use, decode_native_budget_recording,
    decode_native_operation_journal, encode_native_budget_recording,
    encode_native_operation_journal, evidence, prepare_or_unpreparable, EvidenceUse,
    NativeCommSource, NativeRecordingWireLimits, Prepared, RefusedEvent,
};
use crate::rust::interpreter::accounting::owner_funding::{
    OwnerCommExtras, OwnerFundingBinding, OwnerPurseSet, OwnerTable,
};
use crate::rust::interpreter::accounting::phlo_execution::PhloFailure;
use crate::rust::interpreter::accounting::Sig;
use crate::rust::interpreter::errors::InterpreterError;
use crate::rust::interpreter::test_utils::resources::create_runtimes;

fn channel(id: i64) -> Par {
    Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::GInt(id)),
    }])
}

fn charge(amount: u64) -> ByteCharge {
    ByteCharge {
        introduction_bytes: 0,
        transfer_bytes: amount,
        trace_bytes: 0,
    }
}

fn bytes32(bytes: &[u8]) -> [u8; 32] { bytes.try_into().expect("a hash has 32 bytes") }

fn budget_with(settings: NativeRuntimeConfig) -> RuntimeBudget {
    let budget = RuntimeBudget::new(Cost::unsafe_max());
    budget
        .reset_for_native_execution(settings)
        .expect("native execution starts");
    budget
}

fn limited(limits: EvidenceUse) -> RuntimeBudget {
    budget_with(config(1_000_000, [0, 0, 1, 0]).with_evidence_limits(limits))
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): runs `action` under
/// the operation context of row `index`, as RSpace runs an operation.
fn in_operation<T>(budget: &RuntimeBudget, index: u64, action: impl FnOnce() -> T) -> T {
    operation_context::scope(
        OperationOrder {
            session: budget.deploy_id(),
            path: vec![(index, 0)].into(),
        },
        async { action() },
    )
    .now_or_never()
    .expect("the operation completes at once")
}

fn start(
    budget: &RuntimeBudget,
    source: RSpaceOperationSource<'_>,
    channels: &[Par],
) -> Result<OperationOrder, InterpreterError> {
    budget
        .start_native_owner_operation(source, channels, &[])
        .map(|(name, _)| name.expect("native accounting names each row"))
}

fn introduce(budget: &RuntimeBudget, produce: &Produce) -> Result<(), InterpreterError> {
    budget.reserve_produce_introduction_measured(
        bytes32(produce.hash.0.as_slice()),
        &authority(1),
        charge(1),
        produce.persistent,
    )
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): plays one produce row
/// `index` whose introduction is granted, completed `Stored`.
fn stored_produce(budget: &RuntimeBudget, index: u64, produce: &Produce, on: &Par) {
    in_operation(budget, index, || {
        let source = RSpaceOperationSource::Produce(produce);
        let name = start(budget, source, std::slice::from_ref(on)).expect("the produce starts");
        operation_context::sync_scope(name, || {
            introduce(budget, produce).expect("the introduction fits");
            budget.finish_native_operation(source, RSpaceOperationCompletion::Stored);
        });
    });
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the base and used
/// evidence of the run, its limits and its refused event.
fn evidence(budget: &RuntimeBudget) -> (EvidenceUse, EvidenceUse, Option<RefusedEvent>) {
    let state = budget.authority_state.lock().expect("authority state");
    let native = state.native.as_ref().expect("native execution is active");
    let limits = native
        .evidence_limits
        .unwrap_or_else(|| default_evidence_limits(native.limits));
    let used = native
        .evidence_base
        .checked_add(&native.recording.used)
        .expect("the evidence of the run fits u64");
    (used, limits, native.recording.limit)
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): lane K 6.1
/// `RecordWithinCaps` and the control `CheckAfterAdd` (Rocq `admitted_prefix_within_caps_picked`):
/// at the row cap the next start is refused and named, and the admitted evidence stays within the
/// limits.
#[test]
fn the_first_event_over_a_limit_is_named_and_refused() {
    let budget = limited(EvidenceUse {
        rows: 1,
        ..EvidenceUse::UNBOUNDED
    });
    let _accounting = budget.enter_comm_accounting_scope();
    stored_produce(
        &budget,
        0,
        &Produce::create(&channel(1), &7u8, false),
        &channel(1),
    );
    let second = Produce::create(&channel(2), &8u8, false);
    let refused = in_operation(&budget, 1, || {
        start(&budget, RSpaceOperationSource::Produce(&second), &[
            channel(2),
        ])
    });
    assert!(matches!(
        refused,
        Err(InterpreterError::RecordingLimitExceeded)
    ));
    let (used, limits, limit) = evidence(&budget);
    let named = Some(RefusedEvent::Start {
        source: bytes32(second.hash.0.as_slice()),
    });
    assert_eq!(limit, named);
    assert!(used.fits(&limits));
    let recording = budget
        .native_budget_recording()
        .expect("a refused start keeps the recording valid")
        .expect("the run records");
    assert_eq!(recording.limit, named);
    let rows = budget
        .native_operation_recording()
        .expect("the journal is valid")
        .expect("the run records rows");
    assert_eq!(rows.len(), 1);
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): lane K 6.1
/// `RecordWithinCaps` and `EveryRunHasAnOutcome`, with the F3 case of
/// `refused_comm_attempt_keeps_the_picked_source`: the COMM attempt over the occurrence limit is
/// named `Attempt{row, Comm}`, and its row keeps the picked source as a source-only COMM. After
/// it, the attempt of a row that started before the limit and every later start are refused
/// without a record.
#[test]
fn every_event_after_a_limit_is_refused_without_a_record() {
    let budget = limited(EvidenceUse {
        occurrences: 2,
        ..EvidenceUse::UNBOUNDED
    });
    let _accounting = budget.enter_comm_accounting_scope();
    let on = channel(1);
    let produce = Produce::create(&on, &7u8, false);
    stored_produce(&budget, 0, &produce, &on);
    let waiting = Produce::create(&channel(2), &9u8, false);
    let waiting_source = RSpaceOperationSource::Produce(&waiting);
    let waiting_name = in_operation(&budget, 1, || {
        start(&budget, waiting_source, &[channel(2)]).expect("the waiting produce starts")
    });
    let consume = Consume::create(&vec![on.clone()], &vec![0u8], &7u8, false);
    let comm = COMM {
        consume: consume.clone(),
        produces: vec![produce.clone()],
        peeks: Default::default(),
        times_repeated: Default::default(),
    };
    let refused = in_operation(&budget, 2, || {
        let source = RSpaceOperationSource::Consume(&consume);
        let name = start(&budget, source, std::slice::from_ref(&on)).expect("the consume starts");
        operation_context::sync_scope(name, || {
            budget
                .observe_native_consume_peeks(&BTreeSet::new())
                .expect("the consume observes its peeks");
            budget
                .reserve_consume_introduction_measured(
                    bytes32(consume.hash.0.as_slice()),
                    &authority(1),
                    charge(1),
                    false,
                )
                .expect("the consume introduction fits");
            budget
                .observe_native_comm_source(&comm)
                .expect("the COMM source fits");
            let refused = budget.reserve_comm_authority_measured(
                bytes32(comm.cost_identity().0.as_slice()),
                &authority(1),
                charge(1),
            );
            budget.finish_native_operation(source, RSpaceOperationCompletion::Rejected);
            refused
        })
    });
    assert_eq!(refused, Err(InterpreterError::RecordingLimitExceeded));
    let named = Some(RefusedEvent::Attempt {
        row: 2,
        stage: NativeAttemptStage::Comm,
    });
    let waiting_attempt = in_operation(&budget, 1, || {
        operation_context::sync_scope(waiting_name, || {
            let refused = introduce(&budget, &waiting);
            budget.finish_native_operation(waiting_source, RSpaceOperationCompletion::Rejected);
            refused
        })
    });
    assert_eq!(
        waiting_attempt,
        Err(InterpreterError::RecordingLimitExceeded)
    );
    let later = Produce::create(&channel(3), &10u8, false);
    let later_start = in_operation(&budget, 3, || {
        start(&budget, RSpaceOperationSource::Produce(&later), &[channel(
            3,
        )])
    });
    assert_eq!(later_start, Err(InterpreterError::RecordingLimitExceeded));
    let (used, limits, limit) = evidence(&budget);
    assert_eq!(limit, named);
    assert!(used.fits(&limits));
    let recording = budget
        .native_budget_recording()
        .expect("a refused event keeps the recording valid")
        .expect("the run records");
    assert_eq!(recording.limit, named);
    assert_eq!(recording.attempts.len(), 2);
    let rows = budget
        .native_operation_recording()
        .expect("the truncated rows are captured under the limit")
        .expect("the run records rows");
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[1].introduction, None);
    assert_eq!(rows[1].completion, RSpaceOperationCompletion::Rejected);
    let kept = rows[2]
        .comm
        .as_ref()
        .expect("the refused COMM keeps its source");
    assert_eq!(kept.observation, None);
    assert_eq!(rows[2].completion, RSpaceOperationCompletion::Rejected);
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the control
/// `InvalidateOnLimit` of step5-design row 21 (lane K 6.1 `EveryRunHasAnOutcome`): a refused
/// attempt publishes its ticket, so the recording stays complete.
#[test]
fn a_refused_attempt_does_not_invalidate_the_recording() {
    let budget = limited(EvidenceUse {
        occurrences: 1,
        ..EvidenceUse::UNBOUNDED
    });
    let _accounting = budget.enter_comm_accounting_scope();
    let first = Produce::create(&channel(1), &7u8, false);
    let second = Produce::create(&channel(2), &8u8, false);
    in_operation(&budget, 0, || introduce(&budget, &first)).expect("the first attempt fits");
    assert_eq!(
        in_operation(&budget, 1, || introduce(&budget, &second)),
        Err(InterpreterError::RecordingLimitExceeded)
    );
    let recording = budget
        .native_budget_recording()
        .expect("the refused attempt published its ticket")
        .expect("the run records");
    assert_eq!(recording.attempts.len(), 1);
    assert!(recording.limit.is_some());
    assert_eq!(budget.native_phlo_usage(), Some(1));
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): recording format F7
/// (lane K 6.1 `TruncatedRowsEncodable`): a row whose introduction a limit refused is captured with
/// an absent introduction and the completion `Rejected`.
#[test]
fn a_limited_recording_captures_truncated_rows() {
    let budget = limited(EvidenceUse {
        occurrences: 0,
        ..EvidenceUse::UNBOUNDED
    });
    let _accounting = budget.enter_comm_accounting_scope();
    let produce = Produce::create(&channel(1), &7u8, false);
    in_operation(&budget, 0, || {
        let source = RSpaceOperationSource::Produce(&produce);
        let name = start(&budget, source, &[channel(1)]).expect("the produce starts");
        operation_context::sync_scope(name, || {
            assert_eq!(
                introduce(&budget, &produce),
                Err(InterpreterError::RecordingLimitExceeded)
            );
            budget.finish_native_operation(source, RSpaceOperationCompletion::Rejected);
        });
    });
    assert_eq!(
        evidence(&budget).2,
        Some(RefusedEvent::Attempt {
            row: 0,
            stage: NativeAttemptStage::ProduceIntroduction,
        })
    );
    let rows = budget
        .native_operation_recording()
        .expect("the truncated row is captured under the limit")
        .expect("the run records rows");
    assert_eq!(rows[0].introduction, None);
    assert_eq!(rows[0].comm, None);
    assert_eq!(rows[0].completion, RSpaceOperationCompletion::Rejected);
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): recording format F7:
/// without a refused event, a row that completes `Rejected` with no introduction is not captured.
#[test]
fn finish_rejects_a_truncated_row_without_a_limit() {
    let budget = budget_with(config(10, [0, 0, 1, 0]));
    let _accounting = budget.enter_comm_accounting_scope();
    let produce = Produce::create(&channel(1), &7u8, false);
    in_operation(&budget, 0, || {
        let source = RSpaceOperationSource::Produce(&produce);
        let name = start(&budget, source, &[channel(1)]).expect("the produce starts");
        operation_context::sync_scope(name, || {
            budget.finish_native_operation(source, RSpaceOperationCompletion::Rejected);
        });
    });
    assert!(budget.native_operation_recording().is_err());
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): revision 2 (F10,
/// kept): a retry over a limit is named as the attempt of its row and stage.
#[test]
fn retry_refusal_is_named_as_an_attempt() {
    let budget = limited(EvidenceUse {
        occurrences: 1,
        ..EvidenceUse::UNBOUNDED
    });
    let _accounting = budget.enter_comm_accounting_scope();
    let on = channel(1);
    let persistent = Produce::create(&on, &7u8, true);
    stored_produce(&budget, 0, &persistent, &on);
    in_operation(&budget, 1, || {
        let source = RSpaceOperationSource::Produce(&persistent);
        let name = start(&budget, source, std::slice::from_ref(&on)).expect("the produce starts");
        operation_context::sync_scope(name, || {
            assert_eq!(
                introduce(&budget, &persistent),
                Err(InterpreterError::RecordingLimitExceeded)
            );
            budget.finish_native_operation(source, RSpaceOperationCompletion::Rejected);
        });
    });
    let recording = budget
        .native_budget_recording()
        .expect("a refused retry keeps the recording valid")
        .expect("the run records");
    assert_eq!(
        recording.limit,
        Some(RefusedEvent::Attempt {
            row: 1,
            stage: NativeAttemptStage::ProduceIntroduction,
        })
    );
    assert!(recording.retries.is_empty());
    assert!(budget.native_operation_recording().is_ok());
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): recording format F5
/// (lane K 6.1 `EveryRunHasAnOutcome`; Rocq `unpreparable_never_fits` and
/// `unpreparable_after_ticket_publishes`): a region limit that the preparation exceeds makes the
/// event unpreparable. It is refused and named even when no evidence limit binds, it publishes its
/// ticket, and it debits nothing. The test also covers `unpreparable_refusal_publishes_its_ticket`.
#[test]
fn preparation_region_limit_becomes_a_named_refusal() {
    let mut settings = config(10, [0, 0, 1, 0]);
    settings.limits.regions = NativePhloRegionLimits {
        regions: 0,
        ..settings.limits.regions
    };
    let budget = budget_with(settings.with_evidence_limits(EvidenceUse::UNBOUNDED));
    let _accounting = budget.enter_comm_accounting_scope();
    let produce = Produce::create(&channel(1), &7u8, false);
    in_operation(&budget, 0, || {
        let source = RSpaceOperationSource::Produce(&produce);
        let name = start(&budget, source, &[channel(1)]).expect("the produce starts");
        operation_context::sync_scope(name, || {
            assert_eq!(
                introduce(&budget, &produce),
                Err(InterpreterError::RecordingLimitExceeded)
            );
            budget.finish_native_operation(source, RSpaceOperationCompletion::Rejected);
        });
    });
    let recording = budget
        .native_budget_recording()
        .expect("the unpreparable event published its ticket")
        .expect("the run records");
    assert_eq!(
        recording.limit,
        Some(RefusedEvent::Attempt {
            row: 0,
            stage: NativeAttemptStage::ProduceIntroduction,
        })
    );
    assert!(recording.attempts.is_empty());
    assert_eq!(budget.native_phlo_usage(), Some(0));
    assert!(budget.native_operation_recording().is_ok());
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): recording format F5,
/// negative control: an internal preparation error (here, no operation context) is no recorded
/// outcome, so it still invalidates the recording.
#[test]
fn internal_preparation_error_still_invalidates() {
    let budget = budget_with(config(10, [0, 0, 1, 0]));
    let _accounting = budget.enter_comm_accounting_scope();
    let produce = Produce::create(&channel(1), &7u8, false);
    assert!(introduce(&budget, &produce).is_err());
    assert!(budget.native_budget_recording().is_err());
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): recording format F5,
/// negative control: an observation without its measurement is an internal mismatch, not a
/// deterministic failure of the event (revision 2, F5: node faults stay errors), so its
/// preparation is an error and not an unpreparable refusal.
#[test]
fn missing_measurement_stays_an_error() {
    let budget = budget_with(config(10, [0, 0, 1, 0]));
    let (preparer, limits) = {
        let state = budget.authority_state.lock().expect("authority state");
        let native = state.native.as_ref().expect("native execution is active");
        (native.reservation.preparer(), native.limits.regions)
    };
    let observation = Arc::new(ByteObservation {
        event_id: [5; 32],
        kind: authority::AuthorityByteEventKind::ProduceIntroduction,
        authority: authority(1),
        measurement: None,
        legacy_amount: None,
        // Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution).
        data_only: Vec::new(),
    });
    assert!(prepare_or_unpreparable(&preparer, observation, limits).is_err());
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the preparation of
/// `authority` by the preparer of a fresh run.
fn prepared_with(authority: CostAuthority) -> Prepared {
    let budget = budget_with(config(10, [0, 0, 1, 0]));
    let (preparer, limits) = {
        let state = budget.authority_state.lock().expect("authority state");
        let native = state.native.as_ref().expect("native execution is active");
        (native.reservation.preparer(), native.limits.regions)
    };
    let observation = Arc::new(ByteObservation {
        event_id: [5; 32],
        kind: authority::AuthorityByteEventKind::ProduceIntroduction,
        authority,
        measurement: Some(charge(1)),
        legacy_amount: None,
        // Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution).
        data_only: Vec::new(),
    });
    prepare_or_unpreparable(&preparer, observation, limits).expect("no node fault")
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): recording format F5
/// (revision 1): a region whose signature is not canonical (here, a compound with unsorted
/// elements) is a deterministic preparation failure, so the event is unpreparable, and the
/// recorder refuses it as `preparation_region_limit_becomes_a_named_refusal` shows. The canonical
/// authority of the same signer prepares.
#[test]
fn non_canonical_signature_becomes_an_unpreparable_refusal() {
    let ground = |byte: u8| CostSignature {
        value: Some(cost_signature::Value::Ground(vec![byte])),
    };
    let mut unsorted = authority(2);
    unsorted.regions[0].signature = Some(CostSignature {
        value: Some(cost_signature::Value::Compound(CostSignatureCompound {
            elements: vec![ground(1), ground(0)],
        })),
    });
    assert!(matches!(prepared_with(unsorted), Prepared::Unpreparable));
    assert!(matches!(prepared_with(authority(2)), Prepared::Charge(_)));
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): recording format F5
/// (revision 1): a region signed by a form that no funding rule supports (here, an unresolved
/// bound level, and a signature with no value) is a deterministic preparation failure, so the
/// event is unpreparable. The canonical check of the region demands rejects these forms before
/// the walk of the leaf units, whose `UnsupportedFundingSignature` arm no canonical signature
/// reaches.
#[test]
fn unsupported_funding_signature_becomes_an_unpreparable_refusal() {
    for value in [Some(cost_signature::Value::BoundLevel(0)), None] {
        let mut unsupported = authority(1);
        unsupported.regions[0].signature = Some(CostSignature { value });
        assert!(matches!(prepared_with(unsupported), Prepared::Unpreparable));
    }
    assert!(matches!(prepared_with(authority(1)), Prepared::Charge(_)));
}

fn no_purse(_: &CostSignature) -> Option<OwnerPurseSet> { None }

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): plays one
/// owner-funded consume row whose COMM matches `datum`, stored with no cost authority, and returns
/// the result of `observe_owned_comm`. With `peek`, the datum is peeked, so its restoration (M7 row
/// 4) fails with `MissingAuthority`. Without it, rows 2-6 pass and the empty COMM authority fails
/// the guard of the canonical reserve.
fn owned_comm_with_unsealed_datum(budget: &RuntimeBudget, peek: bool) -> Result<(), RSpaceError> {
    let on = channel(1);
    let datum = ListParWithRandom::default();
    let produce = Produce::create(&on, &datum, false);
    let consume = Consume::create(&vec![on.clone()], &vec![0u8], &7u8, false);
    let peeks: BTreeSet<i32> = match peek {
        true => BTreeSet::from([0]),
        false => BTreeSet::new(),
    };
    let comm = COMM {
        consume: consume.clone(),
        produces: vec![produce],
        peeks: peeks.clone(),
        times_repeated: Default::default(),
    };
    let continuation = TaggedContinuation::default();
    in_operation(budget, 0, || {
        let source = RSpaceOperationSource::Consume(&consume);
        let (name, handle) = budget
            .start_native_owner_operation(source, std::slice::from_ref(&on), &[])
            .expect("the consume starts");
        let name = name.expect("native accounting names each row");
        let handle = handle.expect("an owner-funded run hands out the operation's handle");
        operation_context::sync_scope(name, || {
            budget
                .observe_native_consume_peeks(&peeks)
                .expect("the consume observes its peeks");
            budget
                .reserve_consume_introduction_measured(
                    bytes32(consume.hash.0.as_slice()),
                    &authority(1),
                    charge(1),
                    false,
                )
                .expect("the client pays the consume introduction");
            let participants = [CommParticipant {
                channel: &on,
                matched: &datum,
                stored: &datum,
                persistent: false,
            }];
            let refused =
                budget.observe_owned_comm(&handle, &comm, &continuation, false, &participants);
            budget.finish_native_operation(source, RSpaceOperationCompletion::Rejected);
            refused
        })
    })
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): recording format F5
/// with H1 (revision 2 Part 4; lane K 6.1 `EveryRunHasAnOutcome` and the control
/// `PrepareErrorBeforeTicketUnsafe`; Rocq `unpreparable_after_ticket_publishes` and the control
/// `nc_prepare_error_before_ticket_halts`): a construction error of an owner-funded COMM after its
/// source is observed is unpreparable. The injected failures are a peeked datum stored with no
/// cost authority (M7 row 4) and an empty COMM authority (the guard of the canonical reserve).
/// Rows 2, 3, 5 and 6 are guards that no input reaches (revision 2, M7). Play refuses the COMM,
/// named `Attempt{row, Comm}`, with no attempt recorded for it; the row keeps its source as COMM
/// tag 2; and the recording and the journal stay valid.
#[test]
fn comm_construction_errors_after_the_ticket_are_unpreparable() {
    for peek in [true, false] {
        let binding = Arc::new(OwnerFundingBinding::new(
            BTreeSet::from([Sig::Ground(vec![0]).lane_hash()]),
            no_purse,
            OwnerTable::empty(0),
        ));
        let budget = budget_with(config(10, [0, 0, 1, 0]).with_owner_funding(binding));
        let _accounting = budget.enter_comm_accounting_scope();
        assert_eq!(
            owned_comm_with_unsealed_datum(&budget, peek),
            Err(RSpaceError::RecordingLimitExceeded),
            "peek={peek}"
        );
        let recording = budget
            .native_budget_recording()
            .expect("the unpreparable COMM keeps the recording valid")
            .expect("the run records");
        assert_eq!(
            recording.limit,
            Some(RefusedEvent::Attempt {
                row: 0,
                stage: NativeAttemptStage::Comm,
            }),
            "peek={peek}"
        );
        assert_eq!(recording.attempts.len(), 1, "peek={peek}");
        let rows = budget
            .native_operation_recording()
            .expect("the source-only row is captured under the limit")
            .expect("the run records rows");
        let kept = rows[0]
            .comm
            .as_ref()
            .expect("the row keeps the COMM source");
        assert_eq!(kept.observation, None, "peek={peek}");
        assert_eq!(rows[0].completion, RSpaceOperationCompletion::Rejected);
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording format F3):
/// lane K 6.1 `PickRecordedBeforeCandidateCost` and the control `BoundInUsedUnsafe` (Rocq
/// `comm_source_bound_ge_candidate`): a COMM source is tested at the bound B(k) of its row and adds
/// its actual evidence a(s) once. The COMM attempt over the occurrence limit is refused, named
/// `Attempt{row, Comm}`, and adds nothing, and the row keeps the picked source as COMM tag 2.
#[test]
fn refused_comm_attempt_keeps_the_picked_source() {
    let budget = limited(EvidenceUse {
        occurrences: 1,
        ..EvidenceUse::UNBOUNDED
    });
    let _accounting = budget.enter_comm_accounting_scope();
    let on = channel(1);
    let produce = Produce::create(&on, &7u8, false);
    let comm = COMM {
        consume: Consume::create(&vec![on.clone()], &vec![0u8], &7u8, false),
        produces: vec![produce.clone()],
        peeks: Default::default(),
        times_repeated: Default::default(),
    };
    let picked = NativeCommSource::capture(&comm).expect("the COMM source captures");
    let (before, after, refused) = in_operation(&budget, 0, || {
        let source = RSpaceOperationSource::Produce(&produce);
        let name = budget
            .start_native_owner_operation(source, std::slice::from_ref(&on), &[vec![on.clone()]])
            .expect("the produce starts")
            .0
            .expect("native accounting names each row");
        operation_context::sync_scope(name, || {
            introduce(&budget, &produce).expect("the introduction fits");
            let before = evidence(&budget).0;
            budget
                .observe_native_comm_source(&comm)
                .expect("the COMM source fits at its bound");
            let after = evidence(&budget).0;
            let refused = budget.reserve_comm_authority_measured(
                bytes32(comm.cost_identity().0.as_slice()),
                &authority(1),
                charge(1),
            );
            budget.finish_native_operation(source, RSpaceOperationCompletion::Rejected);
            (before, after, refused)
        })
    });
    assert_eq!(refused, Err(InterpreterError::RecordingLimitExceeded));
    assert_eq!(before.checked_add(&comm_source_use(&picked)), Some(after));
    let (used, _, limit) = evidence(&budget);
    assert_eq!(used, after, "the refused attempt adds nothing");
    assert_eq!(
        limit,
        Some(RefusedEvent::Attempt {
            row: 0,
            stage: NativeAttemptStage::Comm,
        })
    );
    let rows = budget
        .native_operation_recording()
        .expect("the source-only row is captured under the limit")
        .expect("the run records rows");
    let kept = rows[0]
        .comm
        .as_ref()
        .expect("the row keeps the COMM source");
    assert!(kept.source.matches(&comm));
    assert_eq!(kept.observation, None);
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording format F5):
/// revision 1, lane K 6.1 control `PrepareErrorDropsTicketUnsafe` (Rocq `unpreparable_never_fits`
/// and `unpreparable_after_ticket_publishes`): an unpreparable event is refused under evidence
/// limits that bound nothing, and its ticket is published at the refusal, while its row is still
/// open, so the recording is complete at once.
#[test]
fn unpreparable_refusal_publishes_its_ticket() {
    let mut settings = config(1_000_000, [0, 0, 1, 0]);
    settings.limits.regions = NativePhloRegionLimits {
        regions: 0,
        ..settings.limits.regions
    };
    let budget = budget_with(settings.with_evidence_limits(EvidenceUse::UNBOUNDED));
    let _accounting = budget.enter_comm_accounting_scope();
    let produce = Produce::create(&channel(1), &7u8, false);
    in_operation(&budget, 0, || {
        let source = RSpaceOperationSource::Produce(&produce);
        let name = start(&budget, source, &[channel(1)]).expect("the produce starts");
        operation_context::sync_scope(name, || {
            assert_eq!(
                introduce(&budget, &produce),
                Err(InterpreterError::RecordingLimitExceeded)
            );
            {
                let state = budget.authority_state.lock().expect("authority state");
                let native = state.native.as_ref().expect("native execution is active");
                native
                    .ensure_recording_complete()
                    .expect("the refusal published the ticket");
                assert!(native.recording.limit.is_some());
            }
            budget.finish_native_operation(source, RSpaceOperationCompletion::Rejected);
        });
    });
    assert!(budget.native_budget_recording().is_ok());
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording format F5):
/// revision 1: the restoration of a peek COMM whose authority exceeds the encoded authority bytes
/// makes the COMM unpreparable. Play refuses it, named `Attempt{row, Comm}`; the row keeps its
/// source; and the recording stays valid. The COMM's own authority fits.
#[test]
fn restoration_authority_byte_limit_becomes_a_named_refusal() {
    let small = authority(1);
    let mut settings = config(1_000_000, [0, 0, 1, 0]);
    settings.limits.regions = NativePhloRegionLimits {
        regions: 1000,
        encoded_authority_bytes: small.encoded_len(),
    };
    let binding = Arc::new(OwnerFundingBinding::new(
        BTreeSet::from([Sig::Ground(vec![0]).lane_hash()]),
        no_purse,
        OwnerTable::empty(0),
    ));
    let budget = budget_with(
        settings
            .with_owner_funding(binding)
            .with_evidence_limits(EvidenceUse::UNBOUNDED),
    );
    let _accounting = budget.enter_comm_accounting_scope();
    let mut signed = Vec::with_capacity(3);
    signed.extend((0..3u8).map(|signer| {
        let signature = authority::sig_to_cost_signature(&Sig::Ground(vec![signer]))
            .expect("a ground signature");
        authority::cost_region(&signature, b"restored", 0).expect("a region")
    }));
    let restored = canonical_regions(&signed)
        .expect("distinct restored regions")
        .into_authority();
    assert!(restored.encoded_len() > small.encoded_len());
    let on = channel(1);
    let datum = Produce::create(&on, &7u8, false);
    let consume = Consume::create(&vec![on.clone()], &vec![0u8], &7u8, false);
    let comm = COMM {
        consume: consume.clone(),
        produces: vec![datum.clone()],
        peeks: BTreeSet::from([0]),
        times_repeated: Default::default(),
    };
    let refused = in_operation(&budget, 0, || {
        let source = RSpaceOperationSource::Consume(&consume);
        let name = start(&budget, source, std::slice::from_ref(&on)).expect("the consume starts");
        operation_context::sync_scope(name, || {
            budget
                .observe_native_consume_peeks(&BTreeSet::from([0]))
                .expect("the consume observes its peeks");
            budget
                .reserve_consume_introduction_measured(
                    bytes32(consume.hash.0.as_slice()),
                    &small,
                    charge(1),
                    false,
                )
                .expect("the client pays the consume introduction");
            budget
                .observe_native_comm_source(&comm)
                .expect("the COMM source fits");
            let refused = budget.reserve_comm_authority_owned(
                bytes32(comm.cost_identity().0.as_slice()),
                canonical_regions(&small.regions).expect("a canonical COMM authority"),
                charge(1),
                OwnerCommExtras {
                    transferee: None,
                    restorations: vec![Arc::new(ByteObservation {
                        event_id: [6; 32],
                        kind: authority::AuthorityByteEventKind::ProduceIntroduction,
                        authority: restored,
                        measurement: Some(charge(1)),
                        legacy_amount: None,
                        // Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution).
                        data_only: Vec::new(),
                    })],
                    firing: None,
                },
                // Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution): no data-only mask.
                Vec::new(),
            );
            budget.finish_native_operation(source, RSpaceOperationCompletion::Rejected);
            refused
        })
    });
    assert_eq!(refused, Err(InterpreterError::RecordingLimitExceeded));
    let recording = budget
        .native_budget_recording()
        .expect("the unpreparable COMM keeps the recording valid")
        .expect("the run records");
    assert_eq!(
        recording.limit,
        Some(RefusedEvent::Attempt {
            row: 0,
            stage: NativeAttemptStage::Comm,
        })
    );
    assert_eq!(recording.attempts.len(), 1);
    let rows = budget
        .native_operation_recording()
        .expect("the source-only row is captured under the limit")
        .expect("the run records rows");
    assert!(rows[0]
        .comm
        .as_ref()
        .is_some_and(|comm| comm.observation.is_none()));
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): six produce rows,
/// each on its own channel of the join `join`, each with a COMM of the whole join. It returns the
/// evidence before each COMM source and the result of the COMM.
fn joined_rows(
    budget: &RuntimeBudget,
    join: &[Par],
) -> Vec<(EvidenceUse, Result<(), InterpreterError>)> {
    let mut outcomes = Vec::with_capacity(6);
    for row in 0..6u64 {
        let index = usize::try_from(row).expect("a small row");
        let on = &join[index];
        let produce = Produce::create(on, &row, false);
        let mut produces = Vec::with_capacity(join.len());
        produces.extend(join.iter().enumerate().map(|(position, channel)| {
            match position == index {
                true => produce.clone(),
                false => Produce::create(
                    channel,
                    &(row * 10_000 + u64::try_from(position).expect("a small position")),
                    false,
                ),
            }
        }));
        let comm = COMM {
            consume: Consume::create(&join.to_vec(), &vec![0u8; join.len()], &row, false),
            produces,
            peeks: Default::default(),
            times_repeated: Default::default(),
        };
        outcomes.push(in_operation(budget, row, || {
            let source = RSpaceOperationSource::Produce(&produce);
            let name = budget
                .start_native_owner_operation(source, std::slice::from_ref(on), &[join.to_vec()])
                .expect("the produce starts")
                .0
                .expect("native accounting names each row");
            operation_context::sync_scope(name, || {
                introduce(budget, &produce).expect("the introduction fits");
                let before = evidence(budget).0;
                let result = budget.observe_native_comm_source(&comm).and_then(|()| {
                    budget.reserve_comm_authority_measured(
                        bytes32(comm.cost_identity().0.as_slice()),
                        &authority(1),
                        charge(1),
                    )
                });
                let completion = match result {
                    Ok(()) => RSpaceOperationCompletion::Matched,
                    Err(_) => RSpaceOperationCompletion::Rejected,
                };
                budget.finish_native_operation(source, completion);
                (before, result)
            })
        }));
    }
    outcomes
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording format F3):
/// revision 1 (lane K 6.1 control `BoundInUsedUnsafe`): a 1,000-channel join and six COMMs. Each
/// source is tested at B(1000) and adds its actual evidence, so at the journal byte limit
/// `used + B(1000)` of the last source play refuses nothing and `used` equals that of the run
/// without limits. Counting each earlier source at its bound would refuse the last one there. One
/// byte less refuses the last source, named `CommSource{row}`.
#[test]
fn used_counts_actual_source_bytes() {
    let mut join = Vec::with_capacity(1000);
    join.extend((0..1000).map(channel));
    let run = |limits: EvidenceUse| {
        let budget = limited(limits);
        let _accounting = budget.enter_comm_accounting_scope();
        let outcomes = joined_rows(&budget, &join);
        let (used, _, limit) = evidence(&budget);
        let rows = budget
            .native_operation_recording()
            .expect("the journal is valid")
            .expect("the run records rows");
        (outcomes, used, limit, rows)
    };
    let (unbounded, used, limit, rows) = run(EvidenceUse::UNBOUNDED);
    let actual = rows[5]
        .comm
        .as_ref()
        .map(|comm| comm_source_use(&comm.source))
        .expect("the last row keeps its COMM source");
    assert_eq!(limit, None);
    assert!(unbounded.iter().all(|(_, result)| result.is_ok()));
    let bound = comm_source_bound(join.len());
    let last = unbounded.last().expect("six rows").0;
    let honest = last.operation_bytes + bound.operation_bytes;
    let margin = bound
        .operation_bytes
        .checked_sub(actual.operation_bytes)
        .expect("B(1000) covers the source");
    let counted_at_bound = last.operation_bytes + 5 * margin;
    assert!(
        counted_at_bound + bound.operation_bytes > honest,
        "counting each earlier source at B(1000) refuses the last source at the honest limit"
    );
    let (at_limit, at_limit_used, limit, _) = run(EvidenceUse {
        operation_bytes: honest,
        ..EvidenceUse::UNBOUNDED
    });
    assert_eq!(limit, None);
    assert!(at_limit.iter().all(|(_, result)| result.is_ok()));
    assert_eq!(at_limit_used, used);
    let (below, _, limit, _) = run(EvidenceUse {
        operation_bytes: honest - 1,
        ..EvidenceUse::UNBOUNDED
    });
    assert_eq!(limit, Some(RefusedEvent::CommSource { row: 5 }));
    assert!(below[..5].iter().all(|(_, result)| result.is_ok()));
    assert_eq!(below[5].1, Err(InterpreterError::RecordingLimitExceeded));
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): design section 5
/// (step5-design row 21; lane K 6.1 `EveryRunHasAnOutcome`): a term over an evidence limit is a
/// recorded failure. Its evaluation returns `Ok` with the error `RecordingLimitExceeded`, which is
/// a user failure, and the recording stays valid, with the refused start named.
#[tokio::test]
async fn limit_refusal_leaves_the_recording_valid() {
    let mut manager = InMemoryStoreManager::new();
    let stores = manager.r_space_stores().await.expect("in-memory stores");
    let (mut runtime, _, _) = create_runtimes(stores, false, &mut Vec::new()).await;
    runtime
        .cost
        .set_deploy_signature_funded(b"limit run", Sig::Ground(vec![0x51]));
    let evaluation = runtime
        .evaluate_with_native_phlo(
            r#"@"a"!(1) | @"b"!(2)"#,
            HashMap::new(),
            Blake2b512Random::create_from_bytes(b"limit run"),
            None,
            config(1_000_000, [0, 0, 1, 0]).with_evidence_limits(EvidenceUse {
                rows: 1,
                ..EvidenceUse::UNBOUNDED
            }),
        )
        .await
        .expect("a refused start is a recorded failure, not an Err");
    assert!(evaluation
        .errors
        .contains(&InterpreterError::RecordingLimitExceeded));
    assert_eq!(
        classify_errors(&evaluation.errors).expect("classification allocates"),
        EvaluationFailureSummary::single(PhloFailure::User)
    );
    let recording = runtime
        .cost
        .native_budget_recording()
        .expect("the refused start keeps the recording valid")
        .expect("the run records");
    assert!(matches!(recording.limit, Some(RefusedEvent::Start { .. })));
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): one produce row of a
/// generated run: its channel, its persistence, an earlier persistent produce that it repeats (a
/// retry), the regions of its authority, and the peek flag of each bind of its COMM, if it has one.
#[derive(Clone, Debug)]
struct GeneratedRow {
    channel: u8,
    persistent: bool,
    repeat: Option<usize>,
    regions: usize,
    comm: Option<Vec<bool>>,
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the generated runs of
/// the proptests below.
fn generated_rows() -> impl Strategy<Value = Vec<GeneratedRow>> {
    proptest::collection::vec(
        (
            0u8..4,
            any::<bool>(),
            proptest::option::weighted(0.25, 0usize..8),
            1usize..=3,
            proptest::option::weighted(0.5, proptest::collection::vec(any::<bool>(), 1..=3)),
        )
            .prop_map(
                |(channel, persistent, repeat, regions, comm)| GeneratedRow {
                    channel,
                    persistent,
                    repeat,
                    regions,
                    comm,
                },
            ),
        1..10,
    )
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): a canonical authority
/// with `regions` regions of distinct signers.
fn generated_authority(regions: usize) -> CostAuthority {
    let mut signed = Vec::with_capacity(regions);
    signed.extend((0..regions).map(|signer| {
        let signer = u8::try_from(signer).expect("a small signer");
        let signature = authority::sig_to_cost_signature(&Sig::Ground(vec![signer]))
            .expect("a ground signature");
        authority::cost_region(&signature, b"generated", 0).expect("a region")
    }));
    canonical_regions(&signed)
        .expect("distinct generated regions")
        .into_authority()
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): plays the generated
/// run `rows`, one row at a time, and calls `check` after each row. Every refusal of a start, an
/// introduction, a COMM source or a COMM attempt must be a limit refusal, and the row completes
/// as RSpace completes it.
fn play_generated(
    budget: &RuntimeBudget,
    rows: &[GeneratedRow],
    mut check: impl FnMut(&RuntimeBudget),
) {
    let mut persistent: Vec<(Par, Produce, usize)> = Vec::with_capacity(rows.len());
    for (index, row) in rows.iter().enumerate() {
        let order = u64::try_from(index).expect("a small row");
        let repeated = match (row.repeat, persistent.is_empty()) {
            (Some(which), false) => Some(persistent[which % persistent.len()].clone()),
            _ => None,
        };
        let (on, produce, regions) = match repeated {
            Some(repeated) => repeated,
            None => {
                let on = channel(i64::from(row.channel));
                let produce = Produce::create(&on, &order, row.persistent);
                (on, produce, row.regions)
            }
        };
        let signed = generated_authority(regions);
        let join = row.comm.as_ref().map(|peeks| {
            let mut join = Vec::with_capacity(peeks.len());
            join.push(on.clone());
            join.extend(
                (1..peeks.len())
                    .map(|bind| channel(100 + i64::try_from(bind).expect("a small bind"))),
            );
            join
        });
        let comm = match (row.comm.as_ref(), join.as_ref()) {
            (Some(peeks), Some(join)) => {
                let mut produces = Vec::with_capacity(join.len());
                produces.push(produce.clone());
                produces.extend(join.iter().enumerate().skip(1).map(|(bind, channel)| {
                    Produce::create(
                        channel,
                        &(order * 10 + u64::try_from(bind).expect("a small bind")),
                        false,
                    )
                }));
                let mut peeked = BTreeSet::new();
                peeked.extend(
                    peeks
                        .iter()
                        .enumerate()
                        .filter(|(_, peek)| **peek)
                        .map(|(bind, _)| i32::try_from(bind).expect("a small bind")),
                );
                Some(COMM {
                    consume: Consume::create(join, &vec![0u8; join.len()], &order, false),
                    produces,
                    peeks: peeked,
                    times_repeated: Default::default(),
                })
            }
            _ => None,
        };
        let mut joins = Vec::with_capacity(1);
        joins.extend(join);
        let introduced = in_operation(budget, order, || {
            let source = RSpaceOperationSource::Produce(&produce);
            let name = match budget.start_native_owner_operation(
                source,
                std::slice::from_ref(&on),
                &joins,
            ) {
                Ok((name, _)) => name.expect("native accounting names each row"),
                Err(InterpreterError::RecordingLimitExceeded) => return false,
                Err(error) => panic!("a start fails only at a limit: {error:?}"),
            };
            operation_context::sync_scope(name, || {
                let introduced = budget.reserve_produce_introduction_measured(
                    bytes32(produce.hash.0.as_slice()),
                    &signed,
                    charge(1),
                    produce.persistent,
                );
                let completion = match (&introduced, comm.as_ref()) {
                    (Ok(()), None) => RSpaceOperationCompletion::Stored,
                    (Ok(()), Some(comm)) => {
                        match budget.observe_native_comm_source(comm).and_then(|()| {
                            budget.reserve_comm_authority_measured(
                                bytes32(comm.cost_identity().0.as_slice()),
                                &signed,
                                charge(1),
                            )
                        }) {
                            Ok(()) => RSpaceOperationCompletion::Matched,
                            Err(InterpreterError::RecordingLimitExceeded) => {
                                RSpaceOperationCompletion::Rejected
                            }
                            Err(error) => panic!("a COMM fails only at a limit: {error:?}"),
                        }
                    }
                    (Err(InterpreterError::RecordingLimitExceeded), _) => {
                        RSpaceOperationCompletion::Rejected
                    }
                    (Err(error), _) => panic!("an introduction fails only at a limit: {error:?}"),
                };
                budget.finish_native_operation(source, completion);
                introduced.is_ok()
            })
        });
        if introduced && produce.persistent && row.repeat.is_none() {
            persistent.push((on, produce, regions));
        }
        assert!(
            budget.native_budget_recording().is_ok(),
            "every run has an outcome"
        );
        assert!(
            budget.native_operation_recording().is_ok(),
            "every journal is captured"
        );
        check(budget);
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): wire limits that bind
/// nothing in these runs.
fn wide_wire_limits() -> NativeRecordingWireLimits {
    NativeRecordingWireLimits {
        wire: PhloWireLimits {
            total_bytes: 1 << 24,
            field_bytes: 1 << 24,
        },
        budget: config(1_000_000, [0, 0, 1, 0]).limits,
        operations: 100_000,
        source_entries: 1_000_000,
        footprint_entries: 1_000_000,
        footprint_bytes: 10_000_000,
        predecessor_edges: 1_000_000,
        total_path_segments: 1_000_000,
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): a run configuration
/// with the trace limits `limits`.
fn config_with(limits: NativeBudgetTraceLimits) -> NativeRuntimeConfig {
    with_priced_contract_from(
        1_000_000,
        1_000_000,
        [0, 0, 1, 0],
        0,
        NativeBoundSource::Certificate,
        |contract| {
            NativeRuntimeConfig::new(
                contract.expect("a bound equal to the limit fits every source"),
                limits,
            )
        },
    )
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): wire limits small
/// enough that the generated runs reach them.
fn small_wire_limits() -> impl Strategy<Value = NativeRecordingWireLimits> {
    (
        (256usize..8192, 64usize..8192),
        (0usize..12, 1usize..4, 1usize..4, 32usize..1024),
        (
            0usize..12,
            0usize..48,
            0usize..24,
            0usize..512,
            0usize..24,
            0usize..32,
        ),
    )
        .prop_map(
            |(
                (total_bytes, field_bytes),
                (attempts, path_segments, regions, encoded_authority_bytes),
                (
                    operations,
                    source_entries,
                    footprint_entries,
                    footprint_bytes,
                    predecessor_edges,
                    total_path_segments,
                ),
            )| NativeRecordingWireLimits {
                wire: PhloWireLimits {
                    total_bytes,
                    field_bytes,
                },
                budget: NativeBudgetTraceLimits {
                    attempts,
                    path_segments,
                    regions: NativePhloRegionLimits {
                        regions,
                        encoded_authority_bytes,
                    },
                },
                operations,
                source_entries,
                footprint_entries,
                footprint_bytes,
                predecessor_edges,
                total_path_segments,
            },
        )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): step5-design row
    /// 21 (lane K 6.1 `RecordWithinCaps`): after every row of a generated run, the encoded
    /// recording and journal are no longer than the base and the used evidence in bytes, so the
    /// evidence cost of each admitted event bounds the growth of the encoding.
    #[test]
    fn evidence_cost_bounds_the_encoded_growth(rows in generated_rows()) {
        let budget = limited(EvidenceUse::UNBOUNDED);
        let _accounting = budget.enter_comm_accounting_scope();
        let wire = wide_wire_limits();
        play_generated(&budget, &rows, |budget| {
            let (used, _, _) = evidence(budget);
            let recording = budget
                .native_budget_recording()
                .expect("the recording is valid")
                .expect("the run records");
            let journal = budget
                .native_operation_recording()
                .expect("the journal is valid")
                .expect("the run records rows");
            let recording_bytes = encode_native_budget_recording(&recording, wire)
                .expect("the recording encodes")
                .len();
            let journal_bytes = encode_native_operation_journal(&journal, &recording.paths, wire)
                .expect("the journal encodes")
                .len();
            assert!(
                u64::try_from(recording_bytes).expect("a small encoding") <= used.recording_bytes,
                "recording {recording_bytes} > {}", used.recording_bytes
            );
            assert!(
                u64::try_from(journal_bytes).expect("a small encoding") <= used.operation_bytes,
                "journal {journal_bytes} > {}", used.operation_bytes
            );
        });
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): step5-design row
    /// 21 (lane K 6.1 `RecordWithinCaps` and `TruncatedRowsEncodable`): under the evidence limits
    /// of random wire limits, whatever play admits encodes under those wire limits.
    #[test]
    fn the_encoders_never_fail_after_admission(
        rows in generated_rows(),
        wire in small_wire_limits(),
    ) {
        let limits = EvidenceUse::limits(
            wire,
            usize::MAX,
            usize::MAX,
            wire.budget.regions,
            NativePhloPurseLimits {
                bindings: usize::MAX,
                encoded_binding_bytes: usize::MAX,
            },
        );
        let budget = budget_with(config_with(wire.budget).with_evidence_limits(limits));
        let _accounting = budget.enter_comm_accounting_scope();
        play_generated(&budget, &rows, |budget| {
            let recording = budget
                .native_budget_recording()
                .expect("the recording is valid")
                .expect("the run records");
            let journal = budget
                .native_operation_recording()
                .expect("the journal is valid")
                .expect("the run records rows");
            let encoded = encode_native_budget_recording(&recording, wire);
            assert!(encoded.is_ok(), "{encoded:?}");
            let encoded = encode_native_operation_journal(&journal, &recording.paths, wire);
            assert!(encoded.is_ok(), "{encoded:?}");
        });
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): step5-design row
    /// 21 (lane K 6.1 `RecordWithinCaps`): the attempts and retries of a run never exceed its
    /// attempt limit, which is the occurrence limit of its default evidence limits.
    #[test]
    fn observations_never_exceed_the_attempt_limit(
        rows in generated_rows(),
        attempts in 0usize..8,
    ) {
        let trace = NativeBudgetTraceLimits {
            attempts,
            ..config(1_000_000, [0, 0, 1, 0]).limits
        };
        let budget = budget_with(config_with(trace));
        let _accounting = budget.enter_comm_accounting_scope();
        play_generated(&budget, &rows, |budget| {
            let recording = budget
                .native_budget_recording()
                .expect("the recording is valid")
                .expect("the run records");
            assert!(recording.attempts.len() + recording.retries.len() <= attempts);
        });
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a,
    /// M5): revision 2 section 4 row 2 (lane K 6.1 `HonestLimitAccepted`, control
    /// `SourceCountedTwiceUnsafe`): replay's recomputation of `used` from the decoded record equals
    /// the evidence that play admitted, with and without truncations, so the replay checks of the
    /// limit see play's `used` exactly.
    #[test]
    fn replay_recomputes_the_used_evidence_of_play(
        rows in generated_rows(),
        wire in small_wire_limits(),
        limited_run in any::<bool>(),
    ) {
        let limits = match limited_run {
            true => EvidenceUse::limits(
                wire,
                usize::MAX,
                usize::MAX,
                wire.budget.regions,
                NativePhloPurseLimits {
                    bindings: usize::MAX,
                    encoded_binding_bytes: usize::MAX,
                },
            ),
            false => EvidenceUse::UNBOUNDED,
        };
        let budget = limited(limits);
        let _accounting = budget.enter_comm_accounting_scope();
        let wide = wide_wire_limits();
        play_generated(&budget, &rows, |budget| {
            let used = {
                let state = budget.authority_state.lock().expect("authority state");
                state
                    .native
                    .as_ref()
                    .expect("native execution is active")
                    .recording
                    .used
            };
            let recording = budget
                .native_budget_recording()
                .expect("the recording is valid")
                .expect("the run records");
            let journal = budget
                .native_operation_recording()
                .expect("the journal is valid")
                .expect("the run records rows");
            assert_eq!(
                evidence::recorded_use(&recording, &journal, None).map(|(used, _)| used),
                Some(used)
            );
            let recording_bytes =
                encode_native_budget_recording(&recording, wide).expect("the recording encodes");
            let journal_bytes = encode_native_operation_journal(&journal, &recording.paths, wide)
                .expect("the journal encodes");
            let mut decoded =
                decode_native_budget_recording(&recording_bytes, wide).expect("the recording decodes");
            let decoded_rows = decode_native_operation_journal(&journal_bytes, &mut decoded, wide)
                .expect("the journal decodes");
            assert_eq!(
                evidence::recorded_use(&decoded, &decoded_rows, None).map(|(used, _)| used),
                Some(used)
            );
        });
    }
}
