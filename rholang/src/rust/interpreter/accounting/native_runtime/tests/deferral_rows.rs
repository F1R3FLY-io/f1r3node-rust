//! Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S3, S4): the deferral rows and
//! the tag-3 run rows of journal V4: the recorder, the decoder and the journal check (revision 2
//! Part 4, step 6; lane K section 6.3, `NativeFiringRecord`).

use futures::FutureExt;
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::{Expr, Par};
use models::rust::phlo_wire::PhloWireLimits;
use rspace_plus_plus::rspace::operation_context::{self, OperationOrder};
use rspace_plus_plus::rspace::rspace_interface::{
    RSpaceOperationCompletion, RSpaceOperationSource,
};
use rspace_plus_plus::rspace::trace::event::Produce;

use super::*;
use crate::rust::interpreter::accounting::authority::AuthorityByteEventKind;
use crate::rust::interpreter::accounting::byte_accounting::ByteCharge;
use crate::rust::interpreter::accounting::byte_receipts::ByteObservation;
use crate::rust::interpreter::accounting::native_phlo_rules::{
    NativeAttemptStage, NativeBudgetAttempt, NativeBudgetOccurrence, NativeBudgetTraceLimits,
};
use crate::rust::interpreter::accounting::native_runtime::operations::{
    deferred_start_digest, DEFERRED_START_DOMAIN,
};
use crate::rust::interpreter::accounting::precharged;

fn channel(id: i64) -> Par {
    Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::GInt(id)),
    }])
}

fn occurrence(id: u64, stage: NativeAttemptStage) -> NativeBudgetOccurrence {
    NativeBudgetOccurrence {
        session: [0; 32],
        path: fixture_path(id),
        stage,
    }
}

fn observation(id: u8, kind: AuthorityByteEventKind) -> Arc<ByteObservation> {
    Arc::new(ByteObservation {
        event_id: [id; 32],
        kind,
        authority: authority(1),
        measurement: Some(ByteCharge {
            transfer_bytes: 1,
            ..ByteCharge::default()
        }),
        legacy_amount: None,
        // Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution).
        data_only: Vec::new(),
    })
}

fn attempt(row: u64, stage: NativeAttemptStage, id: u8) -> NativeBudgetAttempt {
    let kind = match stage {
        NativeAttemptStage::ProduceIntroduction => AuthorityByteEventKind::ProduceIntroduction,
        NativeAttemptStage::ConsumeIntroduction => AuthorityByteEventKind::ConsumeIntroduction,
        NativeAttemptStage::Comm => AuthorityByteEventKind::Comm,
    };
    NativeBudgetAttempt {
        scope: None,
        firing: None,
        occurrence: occurrence(row, stage),
        observation: observation(id, kind),
        granted: true,
        owner_refused: false,
        restorations: Arc::from([]),
    }
}

fn produce(id: u8) -> NativeProduceSource {
    NativeProduceSource {
        channel: [id; 32],
        hash: [id; 32],
        persistent: false,
    }
}

fn row(
    path: u64,
    source: u8,
    introduction: Option<NativeObservationLink>,
    completion: RSpaceOperationCompletion,
    budget: (usize, usize),
) -> NativeOperationRecord {
    NativeOperationRecord {
        occurrence: NativeOperationOccurrence {
            session: [0; 32],
            path: fixture_path(path),
        },
        source: NativeOperationSource::Produce(produce(source)),
        consume_peeks: None,
        footprint: vec![Arc::from(vec![source])].into(),
        predecessors: Arc::from([]),
        introduction,
        comm: None,
        refusals: Arc::from([]),
        completion,
        budget_start: budget.0,
        budget_end: budget.1,
    }
}

/// Row 0 matches with a granted COMM (attempt 1), which opens the firing. Row 1 is the deferral
/// row of the produce of source 3 in that firing (precharge attempt 2), and row 2 is its run row
/// (introduction tag 3).
fn deferral_fixture() -> (NativeBudgetRecording, Vec<NativeOperationRecord>) {
    let attempts = vec![
        attempt(0, NativeAttemptStage::ProduceIntroduction, 0),
        attempt(0, NativeAttemptStage::Comm, 1),
        attempt(1, NativeAttemptStage::ProduceIntroduction, 2),
    ];
    let mut opener = row(
        0,
        1,
        Some(NativeObservationLink::Attempt(0)),
        RSpaceOperationCompletion::Matched,
        (0, 2),
    );
    opener.comm = Some(NativeCommRecord {
        source: Arc::new(NativeCommSource {
            consume: NativeConsumeSource {
                channels: Arc::from([[1; 32]]),
                hash: [1; 32],
                persistent: false,
            },
            produces: Arc::from([produce(1)]),
            peeks: Arc::from([]),
            repetitions: Arc::from([]),
        }),
        observation: Some(NativeObservationLink::Attempt(1)),
    });
    let mut deferral = row(
        1,
        3,
        Some(NativeObservationLink::Attempt(2)),
        RSpaceOperationCompletion::Deferred { firing: 1 },
        (2, 3),
    );
    deferral.footprint = Arc::from([]);
    let run = row(
        2,
        3,
        Some(NativeObservationLink::Precharged(1)),
        RSpaceOperationCompletion::Stored,
        (3, 3),
    );
    (
        NativeBudgetRecording {
            session: [0; 32],
            attempts: attempts.into(),
            retries: Arc::from([]),
            used: 3,
            paths: fixture_paths(),
            owner_table: Arc::from([]),
            limit: None,
            budget_v5: true,
        },
        vec![opener, deferral, run],
    )
}

// Changed by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 2 (a), (c)
// and (f)): under B2 a deferral row needs the scope flag of its firing on its precharge and a
// firing of the owner fold, so a journal check of this hand-built record without owner funding
// rejects it before the rule that each test names. The four journal-check tests moved to
// owner_ledger/scope_flags.rs, where an owner-funded recorder writes the record and the honest
// record passes. The helper and the tests were:
// fn check(
//     recording: &NativeBudgetRecording,
//     rows: Vec<NativeOperationRecord>,
// ) -> Result<CheckedNativeOperationJournal, NativeOperationJournalError> {
//     with_contract(100, [0, 0, 1, 0], |contract| {
//         contract.check_operation_journal([0; 32], recording, rows.into(), journal_limits())
//     })
// }
//
// /// `PrechargedOnce` and Rocq `precharged_link_charges_once`: the run row's tag-3 link owns no
// /// attempt and adds no usage, so the total is the three granted attempts.
// #[test]
// fn run_row_precharged_link_charges_once() {
//     let (recording, rows) = deferral_fixture();
//     let checked = check(&recording, rows).expect("the deferral and run rows are accepted");
//     assert_eq!(checked.total(), 3);
//     assert_eq!(checked.attempt_count(), 3);
//     assert_eq!(checked.operation_count(), 3);
// }
//
// /// `RunRowTiedToItsDeferral` (S4), control `AcceptedAttemptTie`: one run row per deferral row.
// #[test]
// fn two_run_rows_for_one_deferral_are_rejected() {
//     let (recording, mut rows) = deferral_fixture();
//     let mut second = rows[2].clone();
//     second.occurrence.path = fixture_path(3);
//     second.footprint = Arc::from([]);
//     rows.push(second);
//     assert!(matches!(
//         check(&recording, rows),
//         Err(NativeOperationJournalError::Deferral)
//     ));
// }
//
// /// `RunRowTiedToItsDeferral` (S4): a tag-3 link names a row that completed `Deferred`, with the
// /// same source, and the run row itself does not complete `Deferred`.
// #[test]
// fn run_row_naming_a_non_deferral_row_is_rejected() {
//     let (recording, rows) = deferral_fixture();
//     let mut opener_named = rows.clone();
//     opener_named[2].introduction = Some(NativeObservationLink::Precharged(0));
//     assert!(matches!(
//         check(&recording, opener_named),
//         Err(NativeOperationJournalError::Deferral)
//     ));
//     let mut other_source = rows.clone();
//     other_source[2].source = NativeOperationSource::Produce(produce(4));
//     other_source[2].footprint = vec![Arc::from(vec![4_u8])].into();
//     assert!(matches!(
//         check(&recording, other_source),
//         Err(NativeOperationJournalError::Deferral)
//     ));
//     let mut deferred_run = rows;
//     deferred_run[2].completion = RSpaceOperationCompletion::Deferred { firing: 1 };
//     deferred_run[2].footprint = Arc::from([]);
//     assert!(check(&recording, deferred_run).is_err());
// }
//
// /// `DeferralPrechargeEncodable` (S3): the firing of a deferral row is a granted COMM attempt
// /// before its precharge, and the row has no footprint.
// #[test]
// fn deferral_row_names_an_earlier_granted_comm_attempt() {
//     let (recording, rows) = deferral_fixture();
//     for firing in [0, 2] {
//         let mut changed = rows.clone();
//         changed[1].completion = RSpaceOperationCompletion::Deferred { firing };
//         assert!(
//             matches!(
//                 check(&recording, changed),
//                 Err(NativeOperationJournalError::Deferral)
//             ),
//             "firing {firing}"
//         );
//     }
//     let mut denied = recording.clone();
//     let mut attempts = denied.attempts.to_vec();
//     attempts[1].granted = false;
//     denied.attempts = attempts.into();
//     let mut opener_denied = rows.clone();
//     opener_denied[0].completion = RSpaceOperationCompletion::Rejected;
//     assert!(check(&denied, opener_denied).is_err());
//     let mut footprint = rows;
//     footprint[1].footprint = vec![Arc::from(vec![3_u8])].into();
//     assert!(matches!(
//         check(&recording, footprint),
//         Err(NativeOperationJournalError::Deferral)
//     ));
// }

fn wire_limits() -> NativeRecordingWireLimits {
    NativeRecordingWireLimits {
        wire: PhloWireLimits {
            total_bytes: 1 << 20,
            field_bytes: 1 << 16,
        },
        budget: NativeBudgetTraceLimits {
            attempts: 64,
            path_segments: 4,
            regions: config(100, [0, 0, 1, 0]).limits.regions,
        },
        operations: 64,
        source_entries: 1_024,
        footprint_entries: 1_024,
        footprint_bytes: 1 << 16,
        predecessor_edges: 1_024,
        total_path_segments: 1_024,
    }
}

fn unshared_paths() -> Arc<NativePathTrie> {
    let mut paths = NativePathTrie::new(1_024);
    for id in 0..64 {
        paths
            .intern(PathId::ROOT, &[(id, 0)])
            .expect("fixture path fits");
    }
    Arc::new(paths)
}

fn round_trip(
    recording: &NativeBudgetRecording,
    rows: &[NativeOperationRecord],
) -> Result<Arc<[NativeOperationRecord]>, InterpreterError> {
    let bytes = encode_native_operation_journal(rows, &recording.paths, wire_limits())?;
    let mut decoded = recording.clone();
    decoded.paths = unshared_paths();
    decode_native_operation_journal(&bytes, &mut decoded, wire_limits())
}

/// Journal V4 round trip of completion 4 with its firing and of introduction tag 3.
#[test]
fn deferral_and_run_rows_round_trip_through_journal_v4() {
    let (recording, rows) = deferral_fixture();
    let decoded = round_trip(&recording, &rows).expect("the journal decodes");
    assert_eq!(decoded.as_ref(), rows.as_slice());
}

/// `DeferralPrechargeEncodable` (S3), control `Tag2WithCompletion4`: completion 4 needs a granted
/// introduction link, so an absent introduction (tag 2) with completion 4 is malformed, as is a
/// run row's tag 3 with completion 4, a firing at the attempt count, a deferral row with a
/// footprint, and either new tag without a budget V5 recording.
#[test]
fn completion_4_with_an_absent_introduction_is_malformed() {
    let (recording, rows) = deferral_fixture();
    let mut absent = rows.clone();
    absent[1].introduction = None;
    assert!(round_trip(&recording, &absent).is_err());
    let mut limited = recording.clone();
    limited.limit = Some(RefusedEvent::Attempt {
        row: 1,
        stage: NativeAttemptStage::ProduceIntroduction,
    });
    assert!(round_trip(&limited, &absent).is_err());
    let mut tag3_deferred = rows.clone();
    tag3_deferred[2].completion = RSpaceOperationCompletion::Deferred { firing: 1 };
    tag3_deferred[2].footprint = Arc::from([]);
    assert!(round_trip(&recording, &tag3_deferred).is_err());
    let mut late_firing = rows.clone();
    late_firing[1].completion = RSpaceOperationCompletion::Deferred { firing: 3 };
    assert!(round_trip(&recording, &late_firing).is_err());
    let mut footprint = rows.clone();
    footprint[1].footprint = vec![Arc::from(vec![3_u8])].into();
    assert!(round_trip(&recording, &footprint).is_err());
    let mut forward = rows.clone();
    forward[1].introduction = Some(NativeObservationLink::Precharged(1));
    forward[1].completion = RSpaceOperationCompletion::Stored;
    assert!(round_trip(&recording, &forward).is_err());
    let mut version_three = recording;
    version_three.budget_v5 = false;
    assert!(round_trip(&version_three, &rows).is_err());
}

/// The deferred-start domain separates the start of a deferral row from the start of its run
/// row, so `Start{source}` names one of them.
#[test]
fn deferred_start_digest_differs_from_the_run_start() {
    let source = [7_u8; 32];
    let named = deferred_start_digest(&source);
    assert_ne!(named, source);
    let expected = crypto::rust::hash::blake2b256::Blake2b256::hash_parts([
        DEFERRED_START_DOMAIN,
        source.as_slice(),
    ]);
    assert_eq!(named.as_slice(), &expected[..32]);
    assert_ne!(deferred_start_digest(&[8_u8; 32]), named);
}

fn scope<T>(budget: &RuntimeBudget, index: usize, action: impl FnOnce() -> T) -> T {
    operation_context::scope(
        OperationOrder {
            session: budget.deploy_id(),
            path: vec![(index as u64, 0)].into(),
        },
        async { action() },
    )
    .now_or_never()
    .expect("the scope runs at once")
}

fn introduce(budget: &RuntimeBudget, source: &Produce) -> Result<(), InterpreterError> {
    budget.reserve_produce_introduction_measured(
        source
            .hash
            .0
            .as_slice()
            .try_into()
            .expect("a 32-byte identity"),
        &authority(1),
        ByteCharge {
            introduction_bytes: 0,
            transfer_bytes: 1,
            trace_bytes: 0,
        },
        source.persistent,
    )
}

fn plain_row(budget: &RuntimeBudget, index: usize, source: &Produce, channel: &Par) {
    scope(budget, index, || {
        let reference = RSpaceOperationSource::Produce(source);
        let name = budget
            .start_native_owner_operation(reference, std::slice::from_ref(channel), &[])
            .expect("native operation start")
            .0
            .expect("native accounting names each row");
        operation_context::sync_scope(name, || {
            introduce(budget, source).expect("the introduction is granted");
            budget.finish_native_operation(reference, RSpaceOperationCompletion::Stored);
        });
    });
}

fn deferral_row(budget: &RuntimeBudget, index: usize, source: &Produce, firing: usize) -> usize {
    scope(budget, index, || {
        let reference = RSpaceOperationSource::Produce(source);
        let (name, row) = budget
            .start_native_deferral(reference)
            .expect("native deferral start")
            .0
            .expect("native accounting names each deferral row");
        operation_context::sync_scope(name, || {
            let completion = match introduce(budget, source) {
                Ok(()) => RSpaceOperationCompletion::Deferred { firing },
                Err(_) => RSpaceOperationCompletion::Rejected,
            };
            budget.finish_native_operation(reference, completion);
        });
        row
    })
}

/// The recorder writes a deferral row with no footprint and no predecessor edges, and the next
/// row on the channel depends on the row before the deferral row.
#[test]
fn deferral_row_has_no_footprint_and_no_edges() {
    let budget = RuntimeBudget::new(Cost::unsafe_max());
    budget
        .reset_for_native_execution(config(100, [0, 0, 1, 0]))
        .expect("native execution resets");
    let _accounting = budget.enter_comm_accounting_scope();
    let channel = channel(1);
    let first = Produce::create(&channel, &1u8, false);
    let deferred = Produce::create(&channel, &2u8, false);
    let last = Produce::create(&channel, &3u8, false);
    plain_row(&budget, 0, &first, &channel);
    assert_eq!(deferral_row(&budget, 1, &deferred, 0), 1);
    plain_row(&budget, 2, &last, &channel);
    let rows = budget
        .native_operation_recording()
        .expect("the recording is complete")
        .expect("native recording");
    assert!(rows[1].footprint.is_empty());
    assert!(rows[1].predecessors.is_empty());
    assert_eq!(rows[1].completion, RSpaceOperationCompletion::Deferred {
        firing: 0
    });
    assert_eq!(
        rows[1].introduction,
        Some(NativeObservationLink::Attempt(1))
    );
    assert_eq!(rows[2].predecessors.as_ref(), &[0]);
}

/// `PrechargedOnce`: the run of a deferred operation records introduction tag 3 and pushes no
/// attempt; a second run of the same deferral row is a recording error.
#[test]
fn run_row_records_the_precharged_link_and_no_attempt() {
    let budget = RuntimeBudget::new(Cost::unsafe_max());
    budget
        .reset_for_native_execution(config(100, [0, 0, 1, 0]))
        .expect("native execution resets");
    let _accounting = budget.enter_comm_accounting_scope();
    let channel = channel(1);
    let deferred = Produce::create(&channel, &2u8, false);
    let deferral = deferral_row(&budget, 0, &deferred, 0);
    let attempts = budget
        .native_budget_recording()
        .expect("the recording is complete")
        .expect("native recording")
        .attempts
        .len();
    precharged(deferral, async {
        plain_row(&budget, 1, &deferred, &channel);
    })
    .now_or_never()
    .expect("the run is synchronous");
    let recording = budget
        .native_budget_recording()
        .expect("the recording is complete")
        .expect("native recording");
    assert_eq!(recording.attempts.len(), attempts);
    let rows = budget
        .native_operation_recording()
        .expect("the recording is complete")
        .expect("native recording");
    assert_eq!(
        rows[1].introduction,
        Some(NativeObservationLink::Precharged(0))
    );
    assert_eq!(rows[1].completion, RSpaceOperationCompletion::Stored);
    let again = precharged(deferral, async {
        scope(&budget, 2, || {
            let reference = RSpaceOperationSource::Produce(&deferred);
            let name = budget
                .start_native_owner_operation(reference, std::slice::from_ref(&channel), &[])
                .expect("native operation start")
                .0
                .expect("native accounting names each row");
            operation_context::sync_scope(name, || introduce(&budget, &deferred))
        })
    })
    .now_or_never()
    .expect("the run is synchronous");
    assert!(again.is_err());
}

/// `DeferralPrechargeEncodable` (S3), control `DeniedPrechargeDeferred`: a precharge that the
/// bound denies completes `Rejected`; such a row cannot complete `Deferred`.
#[test]
fn denied_precharge_completes_rejected() {
    let budget = RuntimeBudget::new(Cost::unsafe_max());
    budget
        .reset_for_native_execution(config(0, [0, 0, 1, 0]))
        .expect("native execution resets");
    let _accounting = budget.enter_comm_accounting_scope();
    let deferred = Produce::create(&channel(1), &2u8, false);
    assert_eq!(deferral_row(&budget, 0, &deferred, 0), 0);
    let rows = budget
        .native_operation_recording()
        .expect("the recording is complete")
        .expect("native recording");
    assert_eq!(rows[0].completion, RSpaceOperationCompletion::Rejected);
    let forced = RuntimeBudget::new(Cost::unsafe_max());
    forced
        .reset_for_native_execution(config(0, [0, 0, 1, 0]))
        .expect("native execution resets");
    let _forced_accounting = forced.enter_comm_accounting_scope();
    scope(&forced, 0, || {
        let reference = RSpaceOperationSource::Produce(&deferred);
        let (name, _) = forced
            .start_native_deferral(reference)
            .expect("native deferral start")
            .0
            .expect("native accounting names each deferral row");
        operation_context::sync_scope(name, || {
            assert!(introduce(&forced, &deferred).is_err());
            forced.finish_native_operation(reference, RSpaceOperationCompletion::Deferred {
                firing: 0,
            });
        });
    });
    assert!(forced.native_operation_recording().is_err());
}

/// Added by the ca-canary merge of 2026-11-28 (ruling 1 of 10:32 UTC; step 6; S3, S4; lane K 6.1
/// `RecordWithinCaps`, NativeAttemptReplay `Fits(w)`): S5a counts the step-6 journal bytes, the
/// firing index of completion 4 and the deferral-row index of introduction tag 3, 8 bytes each.
/// For a journal of a plain row, two deferral rows, their two runs and a deferral row whose
/// precharge the bound denies, the shared count of the journal bytes (the base and `used`) equals
/// the encoded length, and replay's recount from the record equals play's `used`. The denied
/// deferral row completes `Rejected` and writes no firing index, so it counts none.
#[test]
fn shared_count_equals_the_encoded_journal_with_deferral_rows() {
    let budget = RuntimeBudget::new(Cost::unsafe_max());
    budget
        .reset_for_native_execution(config(3, [0, 0, 1, 0]))
        .expect("native execution resets");
    let _accounting = budget.enter_comm_accounting_scope();
    let channel = channel(1);
    let first = Produce::create(&channel, &1u8, false);
    let deferred = Produce::create(&channel, &2u8, false);
    let other = Produce::create(&channel, &3u8, false);
    let denied = Produce::create(&channel, &4u8, false);
    plain_row(&budget, 0, &first, &channel);
    let first_deferral = deferral_row(&budget, 1, &deferred, 0);
    let second_deferral = deferral_row(&budget, 2, &other, 0);
    precharged(first_deferral, async {
        plain_row(&budget, 3, &deferred, &channel);
    })
    .now_or_never()
    .expect("the run is synchronous");
    precharged(second_deferral, async {
        plain_row(&budget, 4, &other, &channel);
    })
    .now_or_never()
    .expect("the run is synchronous");
    assert_eq!(deferral_row(&budget, 5, &denied, 0), 5);
    let recording = budget
        .native_budget_recording()
        .expect("the recording is complete")
        .expect("native recording");
    let rows = budget
        .native_operation_recording()
        .expect("the journal is complete")
        .expect("native journal");
    assert_eq!(rows[1].completion, RSpaceOperationCompletion::Deferred {
        firing: 0
    });
    assert_eq!(rows[2].completion, RSpaceOperationCompletion::Deferred {
        firing: 0
    });
    assert_eq!(
        rows[3].introduction,
        Some(NativeObservationLink::Precharged(1))
    );
    assert_eq!(
        rows[4].introduction,
        Some(NativeObservationLink::Precharged(2))
    );
    assert_eq!(rows[5].completion, RSpaceOperationCompletion::Rejected);
    let (used, base) = {
        let state = budget.authority_state.lock().expect("authority state");
        let native = state.native.as_ref().expect("native execution is active");
        (native.recording.used, native.evidence_base)
    };
    let encoded = encode_native_operation_journal(&rows, &recording.paths, wire_limits())
        .expect("the journal encodes");
    assert_eq!(
        base.operation_bytes + used.operation_bytes,
        u64::try_from(encoded.len()).expect("a small journal")
    );
    assert_eq!(
        crate::rust::interpreter::accounting::native_runtime::evidence::recorded_use(
            &recording, &rows, None
        )
        .map(|(used, _)| used),
        Some(used)
    );
}
