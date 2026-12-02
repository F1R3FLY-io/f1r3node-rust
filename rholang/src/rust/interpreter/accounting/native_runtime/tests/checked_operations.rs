use proptest::prelude::*;

use super::*;

#[path = "checked_trace.rs"]
mod trace;
use crate::rust::interpreter::accounting::authority::AuthorityByteEventKind;
use crate::rust::interpreter::accounting::byte_accounting::ByteCharge;
use crate::rust::interpreter::accounting::byte_receipts::ByteObservation;
use crate::rust::interpreter::accounting::native_phlo_rules::{
    NativeBudgetAttempt, NativeBudgetOccurrence,
};
use crate::rust::interpreter::accounting::native_runtime::tests::{
    authority, fixture_path, fixture_paths, journal_limits, with_contract,
};
use crate::rust::interpreter::accounting::native_runtime::{
    NativeBudgetRetry, NativeCommRecord, NativeCommSource, NativeConsumeSource,
    NativeOperationOccurrence, NativeProduceSource,
};

fn occurrence(id: u64, stage: NativeAttemptStage) -> NativeBudgetOccurrence {
    NativeBudgetOccurrence {
        session: [0; 32],
        path: fixture_path(id),
        stage,
    }
}

fn observation(id: u8, kind: AuthorityByteEventKind, amount: u64) -> Arc<ByteObservation> {
    Arc::new(ByteObservation {
        event_id: [id; 32],
        kind,
        authority: authority(1),
        measurement: Some(ByteCharge {
            transfer_bytes: amount,
            ..ByteCharge::default()
        }),
        legacy_amount: None,
        // Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution).
        data_only: Vec::new(),
    })
}

fn produce(id: u8) -> NativeProduceSource {
    NativeProduceSource {
        channel: [id; 32],
        hash: [id; 32],
        persistent: true,
    }
}

fn operation(
    id: u64,
    start: usize,
    end: usize,
    introduction: NativeObservationLink,
) -> NativeOperationRecord {
    NativeOperationRecord {
        occurrence: NativeOperationOccurrence {
            session: [0; 32],
            path: fixture_path(id),
        },
        source: NativeOperationSource::Produce(produce(id as u8)),
        consume_peeks: None,
        footprint: vec![Arc::from(vec![id as u8])].into(),
        predecessors: Arc::from([]),
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the link is optional (F7). It was:
        // introduction,
        introduction: Some(introduction),
        comm: None,
        // Added by G3 (DR-135, S4).
        refusals: Arc::from([]),
        completion: RSpaceOperationCompletion::Stored,
        budget_start: start,
        budget_end: end,
    }
}

fn fixture() -> (NativeBudgetRecording, Arc<[NativeOperationRecord]>) {
    let first = observation(0, AuthorityByteEventKind::ProduceIntroduction, 1);
    let attempts = vec![
        NativeBudgetAttempt {
            // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S2 (b), point 5).
            scope: None,
            firing: None,
            occurrence: occurrence(0, NativeAttemptStage::ProduceIntroduction),
            observation: first.clone(),
            granted: true,
            // Added by G3 (DR-135, S4).
            owner_refused: false,
            // Added by G3 (DR-135, S4 review).
            restorations: Arc::from([]),
        },
        NativeBudgetAttempt {
            // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S2 (b), point 5).
            scope: None,
            firing: None,
            occurrence: occurrence(1, NativeAttemptStage::ProduceIntroduction),
            observation: observation(1, AuthorityByteEventKind::ProduceIntroduction, 1),
            granted: true,
            // Added by G3 (DR-135, S4).
            owner_refused: false,
            // Added by G3 (DR-135, S4 review).
            restorations: Arc::from([]),
        },
        NativeBudgetAttempt {
            // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S2 (b), point 5).
            scope: None,
            firing: None,
            occurrence: occurrence(1, NativeAttemptStage::Comm),
            observation: observation(2, AuthorityByteEventKind::Comm, 1),
            granted: true,
            // Added by G3 (DR-135, S4).
            owner_refused: false,
            // Added by G3 (DR-135, S4 review).
            restorations: Arc::from([]),
        },
    ];
    let retries = vec![NativeBudgetRetry {
        occurrence: occurrence(2, NativeAttemptStage::ProduceIntroduction),
        observation: first,
        accepted_attempt: 0,
        fresh_before: 3,
    }];
    let mut rows = vec![
        operation(0, 0, 1, NativeObservationLink::Attempt(0)),
        operation(1, 1, 3, NativeObservationLink::Attempt(1)),
        operation(2, 3, 3, NativeObservationLink::Retry(0)),
    ];
    rows[1].comm = Some(NativeCommRecord {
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
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the link is optional (F7). It was:
        // observation: NativeObservationLink::Attempt(2),
        observation: Some(NativeObservationLink::Attempt(2)),
    });
    rows[1].completion = RSpaceOperationCompletion::Matched;
    rows[2].footprint = Arc::clone(&rows[0].footprint);
    rows[2].predecessors = Arc::from([0]);
    (
        NativeBudgetRecording {
            session: [0; 32],
            attempts: attempts.into(),
            retries: retries.into(),
            used: 3,
            paths: fixture_paths(),
            // Added by G3 (DR-135, S4).
            owner_table: Arc::from([]),
            // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a).
            limit: None,
            budget_v5: true,
        },
        rows.into(),
    )
}

fn consume_fixture(
    channels: usize,
    peeks: Option<Arc<[i32]>>,
) -> (NativeBudgetRecording, Arc<[NativeOperationRecord]>) {
    let recording = NativeBudgetRecording {
        session: [0; 32],
        attempts: vec![NativeBudgetAttempt {
            // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S2 (b), point 5).
            scope: None,
            firing: None,
            occurrence: occurrence(0, NativeAttemptStage::ConsumeIntroduction),
            observation: observation(0, AuthorityByteEventKind::ConsumeIntroduction, 1),
            granted: true,
            // Added by G3 (DR-135, S4).
            owner_refused: false,
            // Added by G3 (DR-135, S4 review).
            restorations: Arc::from([]),
        }]
        .into(),
        retries: Arc::from([]),
        used: 1,
        paths: fixture_paths(),
        // Added by G3 (DR-135, S4).
        owner_table: Arc::from([]),
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a).
        limit: None,
        budget_v5: true,
    };
    let mut row = operation(0, 0, 1, NativeObservationLink::Attempt(0));
    row.source = NativeOperationSource::Consume(NativeConsumeSource {
        channels: vec![[0; 32]; channels].into(),
        hash: [0; 32],
        persistent: false,
    });
    row.consume_peeks = peeks;
    (recording, vec![row].into())
}

#[test]
fn journal_rejects_missing_unsorted_duplicate_and_out_of_range_peeks() {
    for peeks in [
        None,
        Some(vec![-1]),
        Some(vec![2]),
        Some(vec![0, 0]),
        Some(vec![1, 0]),
    ] {
        let (recording, rows) = consume_fixture(2, peeks.map(Into::into));
        assert!(matches!(
            check(&recording, rows),
            Err(NativeOperationJournalError::Peeks)
        ));
    }
    let (recording, mut rows) = fixture();
    Arc::make_mut(&mut rows)[0].consume_peeks = Some(Arc::from([]));
    assert!(matches!(
        check(&recording, rows),
        Err(NativeOperationJournalError::Peeks)
    ));
}

proptest! {
    #[test]
    fn journal_preserves_every_valid_peek_subset(
        channels in 1usize..64,
        selected in prop::collection::vec(any::<u8>(), 0..64),
    ) {
        let peeks: Arc<[i32]> = selected.into_iter()
            .map(|index| (usize::from(index) % channels) as i32)
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter().collect::<Vec<_>>().into();
        let (recording, rows) = consume_fixture(channels, Some(peeks.clone()));
        let checked = check(&recording, rows).unwrap();
        prop_assert_eq!(checked.operations[0].consume_peeks.as_ref(), Some(&peeks));
    }
}

fn check(
    recording: &NativeBudgetRecording,
    rows: Arc<[NativeOperationRecord]>,
) -> Result<CheckedNativeOperationJournal, NativeOperationJournalError> {
    with_contract(100, [0, 0, 1, 0], |contract| {
        contract.check_operation_journal([0; 32], recording, rows, journal_limits())
    })
}

#[test]
fn journal_accepts_complete_evidence_and_empty_execution() {
    let (recording, rows) = fixture();
    let checked = check(&recording, rows).unwrap();
    assert_eq!(checked.total(), 3);
    assert_eq!(checked.operation_count(), 3);
    assert_eq!(checked.attempt_count(), 3);
    assert_eq!(checked.retry_count(), 1);
    let empty = NativeBudgetRecording {
        session: [0; 32],
        attempts: Arc::from([]),
        retries: Arc::from([]),
        used: 0,
        paths: fixture_paths(),
        // Added by G3 (DR-135, S4).
        owner_table: Arc::from([]),
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a).
        limit: None,
        budget_v5: true,
    };
    assert_eq!(check(&empty, Arc::from([])).unwrap().total(), 0);
}

#[test]
fn journal_rejects_mutated_sessions_occurrences_links_cuts_lifecycle_and_conflicts() {
    for mutation in 0..30 {
        let (mut recording, mut operations) = fixture();
        let rows = Arc::make_mut(&mut operations);
        match mutation {
            0 => recording.session[0] = 1,
            1 => Arc::make_mut(&mut recording.attempts)[0].occurrence.session[0] = 1,
            2 => rows[0].occurrence.session[0] = 1,
            3 => {
                Arc::make_mut(&mut recording.retries)[0].occurrence =
                    recording.attempts[0].occurrence.clone()
            }
            4 => rows[1].occurrence = rows[0].occurrence.clone(),
            5 => Arc::make_mut(&mut recording.attempts)[0].granted = false,
            6 => recording.used += 1,
            7 => Arc::make_mut(&mut recording.retries)[0].accepted_attempt = usize::MAX,
            8 => Arc::make_mut(&mut recording.retries)[0].fresh_before = 0,
            9 => Arc::make_mut(&mut recording.retries)[0].fresh_before = 4,
            10 => {
                Arc::make_mut(&mut recording.retries)[0].occurrence.stage = NativeAttemptStage::Comm
            }
            11 => {
                Arc::make_mut(&mut recording.retries)[0].observation =
                    observation(0, AuthorityByteEventKind::ProduceIntroduction, 2)
            }
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the link is optional (F7). It was:
            // 12 => rows[0].introduction = NativeObservationLink::Attempt(usize::MAX),
            12 => rows[0].introduction = Some(NativeObservationLink::Attempt(usize::MAX)),
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the link is optional (F7). It was:
            // 13 => rows[2].introduction = NativeObservationLink::Retry(usize::MAX),
            13 => rows[2].introduction = Some(NativeObservationLink::Retry(usize::MAX)),
            14 => rows[1].introduction = rows[0].introduction,
            15 => {
                // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the link is optional (F7). It was:
                // rows[0].introduction = NativeObservationLink::Attempt(1);
                rows[0].introduction = Some(NativeObservationLink::Attempt(1));
                // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the link is optional (F7). It was:
                // rows[1].introduction = NativeObservationLink::Attempt(0);
                rows[1].introduction = Some(NativeObservationLink::Attempt(0));
            }
            16 => rows[0].budget_start = 2,
            17 => rows[0].budget_end = 4,
            18 => rows[0].budget_end = 0,
            19 => rows[2].budget_end = 2,
            20 => rows[0].completion = RSpaceOperationCompletion::Rejected,
            21 => rows[1].completion = RSpaceOperationCompletion::Stored,
            22 => rows[2].footprint = vec![Arc::from([0u8]), Arc::from([0u8])].into(),
            23 => rows[2].footprint = vec![Arc::from([1u8]), Arc::from([0u8])].into(),
            24 => rows[2].predecessors = Arc::from([]),
            25 => rows[2].predecessors = Arc::from([2]),
            26 => rows[2].predecessors = Arc::from([0, 0]),
            27 => {
                rows[0].budget_end = 3;
                rows[2].budget_start = 2;
            }
            28 => {
                Arc::make_mut(&mut recording.attempts).swap(1, 2);
                // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the link is optional (F7). It was:
                // rows[1].introduction = NativeObservationLink::Attempt(2);
                rows[1].introduction = Some(NativeObservationLink::Attempt(2));
                // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the link is optional (F7). It was:
                // rows[1].comm.as_mut().unwrap().observation = NativeObservationLink::Attempt(1);
                rows[1].comm.as_mut().unwrap().observation =
                    Some(NativeObservationLink::Attempt(1));
            }
            29 => rows[1].comm = None,
            _ => unreachable!(),
        }
        assert!(
            check(&recording, operations).is_err(),
            "mutation {mutation} was accepted"
        );
    }
}

#[test]
fn journal_rejects_missing_publications_and_duplicate_ownership() {
    let (recording, rows) = fixture();
    assert!(check(&recording, rows[..2].to_vec().into()).is_err());
    let mut duplicate = rows.to_vec();
    duplicate[2].introduction = rows[0].introduction;
    assert!(check(&recording, duplicate.into()).is_err());
}

#[test]
fn journal_bounds_all_variable_collections_before_import() {
    for limit in 0..8 {
        let (recording, rows) = fixture();
        let mut limits = journal_limits();
        match limit {
            0 => limits.operations = 2,
            1 => limits.budget.attempts = 3,
            2 => limits.budget.path_segments = 0,
            3 => limits.total_path_segments = 6,
            4 => limits.source_entries = 0,
            5 => limits.footprint_entries = 2,
            6 => limits.footprint_bytes = 2,
            7 => limits.predecessor_edges = 0,
            _ => unreachable!(),
        }
        let result = with_contract(100, [0, 0, 1, 0], |contract| {
            contract.check_operation_journal([0; 32], &recording, rows, limits)
        });
        assert!(
            matches!(result, Err(NativeOperationJournalError::Limit)),
            "limit {limit}"
        );
    }
}

#[test]
fn journal_preserves_both_independent_operation_orders() {
    for swapped in [false, true] {
        let (recording, rows) = fixture();
        let mut rows = rows.to_vec();
        rows[0].budget_end = 3;
        rows[1].budget_start = 0;
        if swapped {
            rows.swap(0, 1);
            rows[2].predecessors = Arc::from([1]);
        }
        assert!(check(&recording, rows.into()).is_ok());
    }
}

#[test]
fn journal_structural_check_does_not_claim_rspace_authentication() {
    let (recording, rows) = fixture();
    let mut rows = rows.to_vec();
    let NativeOperationSource::Produce(source) = &mut rows[0].source else {
        unreachable!()
    };
    source.hash = [99; 32];
    rows[2].footprint = Arc::from([]);
    rows[2].predecessors = Arc::from([]);
    assert!(check(&recording, rows.into()).is_ok());
}

fn stage_fixture(
    intro_retry: bool,
    comm_retry: bool,
) -> (NativeBudgetRecording, Arc<[NativeOperationRecord]>) {
    let (_, template) = fixture();
    let comm_source = Arc::clone(&template[1].comm.as_ref().unwrap().source);
    let mut attempts = vec![
        NativeBudgetAttempt {
            // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S2 (b), point 5).
            scope: None,
            firing: None,
            occurrence: occurrence(0, NativeAttemptStage::ProduceIntroduction),
            observation: observation(0, AuthorityByteEventKind::ProduceIntroduction, 0),
            granted: true,
            // Added by G3 (DR-135, S4).
            owner_refused: false,
            // Added by G3 (DR-135, S4 review).
            restorations: Arc::from([]),
        },
        NativeBudgetAttempt {
            // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S2 (b), point 5).
            scope: None,
            firing: None,
            occurrence: occurrence(0, NativeAttemptStage::Comm),
            observation: observation(1, AuthorityByteEventKind::Comm, 0),
            granted: true,
            // Added by G3 (DR-135, S4).
            owner_refused: false,
            // Added by G3 (DR-135, S4 review).
            restorations: Arc::from([]),
        },
    ];
    let mut retries = Vec::new();
    let mut links = Vec::new();
    for (accepted, is_retry) in [intro_retry, comm_retry].into_iter().enumerate() {
        let original = &attempts[accepted];
        let occurrence = occurrence(1, original.occurrence.stage);
        let observation = Arc::clone(&original.observation);
        if is_retry {
            links.push(NativeObservationLink::Retry(retries.len()));
            retries.push(NativeBudgetRetry {
                occurrence,
                observation,
                accepted_attempt: accepted,
                fresh_before: attempts.len(),
            });
        } else {
            links.push(NativeObservationLink::Attempt(attempts.len()));
            attempts.push(NativeBudgetAttempt {
                // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S2 (b), point 5).
                scope: None,
                firing: None,
                occurrence,
                observation,
                granted: true,
                // Added by G3 (DR-135, S4).
                owner_refused: false,
                // Added by G3 (DR-135, S4 review).
                restorations: Arc::from([]),
            });
        }
    }
    let end = attempts.len();
    let mut rows = vec![
        operation(0, 0, 2, NativeObservationLink::Attempt(0)),
        operation(1, 2, end, links[0]),
    ];
    for (row, link) in rows
        .iter_mut()
        .zip([NativeObservationLink::Attempt(1), links[1]])
    {
        row.comm = Some(NativeCommRecord {
            source: Arc::clone(&comm_source),
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the link is optional (F7). It was:
            // observation: link,
            observation: Some(link),
        });
        row.completion = RSpaceOperationCompletion::Matched;
    }
    attempts.push(NativeBudgetAttempt {
        // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S2 (b), point 5).
        scope: None,
        firing: None,
        occurrence: occurrence(2, NativeAttemptStage::ProduceIntroduction),
        observation: observation(2, AuthorityByteEventKind::ProduceIntroduction, 0),
        granted: true,
        // Added by G3 (DR-135, S4).
        owner_refused: false,
        // Added by G3 (DR-135, S4 review).
        restorations: Arc::from([]),
    });
    rows.push(operation(
        2,
        end,
        end + 1,
        NativeObservationLink::Attempt(end),
    ));
    (
        NativeBudgetRecording {
            session: [0; 32],
            attempts: attempts.into(),
            retries: retries.into(),
            used: 0,
            paths: fixture_paths(),
            // Added by G3 (DR-135, S4).
            owner_table: Arc::from([]),
            // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a).
            limit: None,
            budget_v5: true,
        },
        rows.into(),
    )
}

#[test]
fn journal_stage_order_matches_all_four_proven_link_combinations() {
    for (intro_retry, comm_retry) in [(false, false), (false, true), (true, false), (true, true)] {
        let (mut recording, mut rows) = stage_fixture(intro_retry, comm_retry);
        assert_eq!(check(&recording, Arc::clone(&rows)).unwrap().total(), 0);
        if intro_retry && comm_retry {
            assert_eq!(rows[1].budget_start, rows[1].budget_end);
            assert_eq!(
                recording.retries[0].fresh_before,
                recording.retries[1].fresh_before
            );
        }
        match (intro_retry, comm_retry) {
            (false, false) => {
                Arc::make_mut(&mut recording.attempts).swap(2, 3);
                let row = &mut Arc::make_mut(&mut rows)[1];
                // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the link is optional (F7). It was:
                // row.introduction = NativeObservationLink::Attempt(3);
                row.introduction = Some(NativeObservationLink::Attempt(3));
                // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the link is optional (F7). It was:
                // row.comm.as_mut().unwrap().observation = NativeObservationLink::Attempt(2);
                row.comm.as_mut().unwrap().observation = Some(NativeObservationLink::Attempt(2));
            }
            (false, true) => Arc::make_mut(&mut recording.retries)[0].fresh_before = 2,
            (true, false) => Arc::make_mut(&mut recording.retries)[0].fresh_before = 3,
            (true, true) => {
                Arc::make_mut(&mut recording.retries)[0].fresh_before = 3;
                Arc::make_mut(&mut rows)[1].budget_end = 3;
            }
        }
        assert!(
            matches!(
                check(&recording, rows),
                Err(NativeOperationJournalError::Stage)
            ),
            "reversed order: intro_retry={intro_retry}, comm_retry={comm_retry}"
        );
    }
}

#[test]
fn journal_completion_matches_every_proven_lifecycle_case() {
    let (_, template) = fixture();
    let source = Arc::clone(&template[1].comm.as_ref().unwrap().source);
    for intro in [true, false] {
        for comm in [None, Some(true), Some(false)] {
            for completion in [
                RSpaceOperationCompletion::Stored,
                RSpaceOperationCompletion::Matched,
                RSpaceOperationCompletion::Rejected,
            ] {
                let mut attempts = vec![NativeBudgetAttempt {
                    // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S2 (b), point 5).
                    scope: None,
                    firing: None,
                    occurrence: occurrence(0, NativeAttemptStage::ProduceIntroduction),
                    observation: observation(
                        0,
                        AuthorityByteEventKind::ProduceIntroduction,
                        u64::from(!intro),
                    ),
                    granted: intro,
                    // Added by G3 (DR-135, S4).
                    owner_refused: false,
                    // Added by G3 (DR-135, S4 review).
                    restorations: Arc::from([]),
                }];
                let mut row = operation(0, 0, 1, NativeObservationLink::Attempt(0));
                row.completion = completion;
                if let Some(granted) = comm {
                    attempts.push(NativeBudgetAttempt {
                        // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S2 (b), point 5).
                        scope: None,
                        firing: None,
                        occurrence: occurrence(0, NativeAttemptStage::Comm),
                        observation: observation(
                            1,
                            AuthorityByteEventKind::Comm,
                            u64::from(!granted),
                        ),
                        granted,
                        // Added by G3 (DR-135, S4).
                        owner_refused: false,
                        // Added by G3 (DR-135, S4 review).
                        restorations: Arc::from([]),
                    });
                    row.budget_end = 2;
                    row.comm = Some(NativeCommRecord {
                        source: Arc::clone(&source),
                        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the link is optional (F7). It was:
                        // observation: NativeObservationLink::Attempt(1),
                        observation: Some(NativeObservationLink::Attempt(1)),
                    });
                }
                let recording = NativeBudgetRecording {
                    session: [0; 32],
                    attempts: attempts.into(),
                    retries: Arc::from([]),
                    used: 0,
                    paths: fixture_paths(),
                    // Added by G3 (DR-135, S4).
                    owner_table: Arc::from([]),
                    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a).
                    limit: None,
                    budget_v5: true,
                };
                let result = with_contract(0, [0, 0, 1, 0], |contract| {
                    contract.check_operation_journal(
                        [0; 32],
                        &recording,
                        Arc::from([row]),
                        journal_limits(),
                    )
                });
                let valid = matches!(
                    (intro, comm, completion),
                    (true, None, RSpaceOperationCompletion::Stored)
                        | (true, Some(true), RSpaceOperationCompletion::Matched)
                        | (false, None, RSpaceOperationCompletion::Rejected)
                        | (true, Some(false), RSpaceOperationCompletion::Rejected)
                );
                assert_eq!(
                    result.is_ok(),
                    valid,
                    "intro={intro}, comm={comm:?}, completion={completion:?}"
                );
                if !valid {
                    assert!(matches!(
                        result,
                        Err(NativeOperationJournalError::Lifecycle)
                    ));
                }
            }
        }
    }
}

#[test]
fn journal_preserves_overflow_denial_and_rejects_retry_of_denied_attempt() {
    let recording = NativeBudgetRecording {
        session: [0; 32],
        attempts: Arc::from([NativeBudgetAttempt {
            // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S2 (b), point 5).
            scope: None,
            firing: None,
            occurrence: occurrence(0, NativeAttemptStage::ProduceIntroduction),
            observation: observation(0, AuthorityByteEventKind::ProduceIntroduction, u64::MAX),
            granted: false,
            // Added by G3 (DR-135, S4).
            owner_refused: false,
            // Added by G3 (DR-135, S4 review).
            restorations: Arc::from([]),
        }]),
        retries: Arc::from([]),
        used: 0,
        paths: fixture_paths(),
        // Added by G3 (DR-135, S4).
        owner_table: Arc::from([]),
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a).
        limit: None,
        budget_v5: true,
    };
    let mut row = operation(0, 0, 1, NativeObservationLink::Attempt(0));
    row.completion = RSpaceOperationCompletion::Rejected;
    with_contract(u64::MAX, [0, 0, 2, 0], |contract| {
        assert_eq!(
            contract
                .check_operation_journal(
                    [0; 32],
                    &recording,
                    Arc::from([row.clone()]),
                    journal_limits(),
                )
                .unwrap()
                .total(),
            0
        );
        let mut invalid = recording.clone();
        invalid.retries = Arc::from([NativeBudgetRetry {
            occurrence: occurrence(1, NativeAttemptStage::ProduceIntroduction),
            observation: Arc::clone(&recording.attempts[0].observation),
            accepted_attempt: 0,
            fresh_before: 1,
        }]);
        let retry = operation(1, 1, 1, NativeObservationLink::Retry(0));
        assert!(matches!(
            contract.check_operation_journal(
                [0; 32],
                &invalid,
                Arc::from([row, retry]),
                journal_limits(),
            ),
            Err(NativeOperationJournalError::Retry)
        ));
    });
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn journal_generated_retry_cuts_match_the_formal_stage_contract(
        intro_retry in any::<bool>(),
        comm_retry in any::<bool>(),
        intro_cut in prop_oneof![0usize..8, any::<usize>()],
        comm_cut in prop_oneof![0usize..8, any::<usize>()],
    ) {
        let (mut recording, mut rows) = stage_fixture(intro_retry, comm_retry);
        let count = recording.attempts.len();
        Arc::make_mut(&mut rows)[1].budget_end = count;
        let mut retry = 0;
        if intro_retry {
            Arc::make_mut(&mut recording.retries)[retry].fresh_before = intro_cut;
            retry += 1;
        }
        if comm_retry {
            Arc::make_mut(&mut recording.retries)[retry].fresh_before = comm_cut;
        }
        let intro_end = if intro_retry { intro_cut } else { 3 };
        let comm_start = if comm_retry { comm_cut } else if intro_retry { 2 } else { 3 };
        let expected = (!intro_retry || (2..=count).contains(&intro_cut))
            && (!comm_retry || (2..=count).contains(&comm_cut))
            && intro_end <= comm_start;
        prop_assert_eq!(check(&recording, rows).is_ok(), expected);
    }

    #[test]
    fn journal_generated_ownership_matches_exact_publication_coverage(
        total in 0usize..8,
        links in prop::collection::vec(0usize..10, 0..12),
    ) {
        let attempts = (0..total).map(|index| NativeBudgetAttempt {
            // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S2 (b), point 5).
            scope: None,
            firing: None,
            occurrence: occurrence(index as u64, NativeAttemptStage::ProduceIntroduction),
            observation: observation(index as u8, AuthorityByteEventKind::ProduceIntroduction, 0),
            granted: true,
            // Added by G3 (DR-135, S4).
            owner_refused: false,
            // Added by G3 (DR-135, S4 review).
            restorations: Arc::from([]),
        }).collect::<Vec<_>>();
        let recording = NativeBudgetRecording {
            session: [0; 32], attempts: attempts.into(), retries: Arc::from([]), used: 0, paths: fixture_paths(),
            // Added by G3 (DR-135, S4).
            owner_table: Arc::from([]),
            // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a).
            limit: None,
            budget_v5: true,
        };
        let rows = links.iter().map(|index| operation(*index as u64, 0, total, NativeObservationLink::Attempt(*index)))
            .collect::<Vec<_>>();
        let mut reference = links;
        reference.sort_unstable();
        let expected = reference == (0..total).collect::<Vec<_>>();
        prop_assert_eq!(check(&recording, rows.into()).is_ok(), expected);
    }
}

/// Added by G3 (DR-135, S4): the checks of the refused COMMs of a row (R6,
/// R7). A refusal lies in the budget interval of its row and before the
/// attempt of its COMM, the refusals are in order, each consume source is
/// refused once, and each refusal of a produce row holds the produce of the
/// row. Refusals need owner funding.
#[test]
fn journal_rejects_a_refusal_outside_its_interval() {
    use crate::rust::interpreter::accounting::native_runtime::NativeRefusal;
    use crate::rust::interpreter::accounting::owner_funding::{
        OwnerFundingBinding, OwnerPurseSet, OwnerTable,
    };

    fn no_purse(_: &models::rhoapi::CostSignature) -> Option<OwnerPurseSet> { None }

    let binding = OwnerFundingBinding::new(Default::default(), no_purse, OwnerTable::empty(0));
    let check_owned = |recording: &NativeBudgetRecording, rows: Arc<[NativeOperationRecord]>| {
        with_contract(100, [0, 0, 1, 0], |contract| {
            contract.check_operation_journal_with_owners(
                [0; 32],
                recording,
                rows,
                journal_limits(),
                Some(&binding),
            )
        })
    };
    let refusal = |consume: u8, position: usize, produce_id: u8| NativeRefusal {
        source: Arc::new(NativeCommSource {
            consume: NativeConsumeSource {
                channels: Arc::from([[1; 32]]),
                hash: [consume; 32],
                persistent: false,
            },
            produces: Arc::from([produce(produce_id)]),
            peeks: Arc::from([]),
            repetitions: Arc::from([]),
        }),
        position,
    };
    let (recording, rows) = fixture();
    let refused = |row: usize, refusals: Vec<NativeRefusal>| -> Arc<[NativeOperationRecord]> {
        let mut rows = rows.to_vec();
        rows[row].refusals = refusals.into();
        rows.into()
    };
    check_owned(
        &recording,
        refused(1, vec![refusal(8, 1, 1), refusal(9, 2, 1)]),
    )
    .expect("two refusals in the interval, before the COMM, in order");
    check_owned(&recording, refused(0, vec![refusal(8, 1, 0)]))
        .expect("a refusal at the end of a stored row");
    for (row, refusals, case) in [
        (1, vec![refusal(8, 0, 1)], "before the interval"),
        (0, vec![refusal(8, 2, 0)], "after the interval"),
        (1, vec![refusal(8, 3, 1)], "after the COMM attempt"),
        (1, vec![refusal(8, 2, 1), refusal(9, 1, 1)], "out of order"),
        (
            1,
            vec![refusal(8, 1, 1), refusal(8, 2, 1)],
            "a consume refused twice",
        ),
        (1, vec![refusal(8, 1, 2)], "without the produce of the row"),
    ] {
        assert!(
            matches!(
                check_owned(&recording, refused(row, refusals)),
                Err(NativeOperationJournalError::Refusal)
            ),
            "{case}"
        );
    }
    assert!(matches!(
        check(&recording, refused(1, vec![refusal(8, 1, 1)])),
        Err(NativeOperationJournalError::OwnerTable)
    ));
}

/// Added by G3 (DR-135, S4 review): with owner funding, the attempt of a
/// peek COMM records the introduction of each non-persistent datum of the
/// COMM, by the identity of its produce hash (R9). The journal check
/// rejects a missing, a wrong or a surplus restoration, and a restoration
/// without owner funding.
#[test]
fn journal_rejects_restorations_that_differ_from_the_peek() {
    use crate::rust::interpreter::accounting::byte_accounting::produce_introduction_identity_of_hash;
    use crate::rust::interpreter::accounting::owner_funding::{
        OwnerFundingBinding, OwnerPurseSet, OwnerTable,
    };

    fn no_purse(_: &models::rhoapi::CostSignature) -> Option<OwnerPurseSet> { None }

    let binding = OwnerFundingBinding::new(Default::default(), no_purse, OwnerTable::empty(0));
    let (recording, rows) = fixture();
    let restored = NativeProduceSource {
        channel: [1; 32],
        hash: [9; 32],
        persistent: false,
    };
    let mut peeking = rows.to_vec();
    let comm = peeking[1]
        .comm
        .as_mut()
        .expect("the fixture row has a COMM");
    let mut source = comm.source.as_ref().clone();
    source.peeks = Arc::from([0]);
    source.produces = vec![produce(1), restored.clone()].into();
    comm.source = Arc::new(source);
    let peeking: Arc<[NativeOperationRecord]> = peeking.into();
    let restoration = |identity: [u8; 32]| {
        Arc::new(ByteObservation {
            event_id: identity,
            ..observation(9, AuthorityByteEventKind::ProduceIntroduction, 0)
                .as_ref()
                .clone()
        })
    };
    let with = |restorations: Vec<Arc<ByteObservation>>| {
        let mut recording = recording.clone();
        let mut attempts = recording.attempts.to_vec();
        attempts[2].restorations = restorations.into();
        recording.attempts = attempts.into();
        recording
    };
    let check_owned = |recording: &NativeBudgetRecording, rows: Arc<[NativeOperationRecord]>| {
        with_contract(100, [0, 0, 1, 0], |contract| {
            contract.check_operation_journal_with_owners(
                [0; 32],
                recording,
                rows,
                journal_limits(),
                Some(&binding),
            )
        })
    };
    let identity = produce_introduction_identity_of_hash(&restored.hash);
    check_owned(&with(vec![restoration(identity)]), Arc::clone(&peeking))
        .expect("the peek records the restoration of its non-persistent datum");
    for (restorations, rows, case) in [
        (vec![], Arc::clone(&peeking), "a missing restoration"),
        (
            vec![restoration([7; 32])],
            Arc::clone(&peeking),
            "a wrong identity",
        ),
        (
            vec![restoration(identity), restoration(identity)],
            Arc::clone(&peeking),
            "a surplus restoration",
        ),
        (
            vec![restoration(identity)],
            Arc::clone(&rows),
            "a COMM that peeks nothing",
        ),
    ] {
        assert!(
            matches!(
                check_owned(&with(restorations), rows),
                Err(NativeOperationJournalError::Restoration)
            ),
            "{case}"
        );
    }
    assert!(matches!(
        check(&with(vec![restoration(identity)]), peeking),
        Err(NativeOperationJournalError::Budget(
            NativeBudgetTraceError::Decision
        ))
    ));
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording format F7):
/// the fixture with its first `attempts` attempts and its first `rows` rows, under the refused
/// event `limit`.
fn limited_fixture(
    limit: RefusedEvent,
    attempts: usize,
    rows: usize,
) -> (NativeBudgetRecording, Vec<NativeOperationRecord>) {
    let (mut recording, all) = fixture();
    recording.attempts = recording.attempts[..attempts].to_vec().into();
    recording.retries = Arc::from([]);
    recording.used = u64::try_from(attempts).expect("a small count");
    recording.limit = Some(limit);
    (recording, all[..rows].to_vec())
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording format F7):
/// lane K 6.1 `ForgedLimitRejected` at the journal check (revision 2 section 2): `CommSource{row}`
/// needs a granted introduction, no COMM and `Rejected`; `Attempt{row, Comm}` a source-only COMM;
/// `Attempt{row, intro}` an absent introduction; and every name needs its row. `Start` names no
/// row.
#[test]
fn journal_checks_the_named_event_against_its_row() {
    let comm_source = |limit| {
        let (recording, mut rows) = limited_fixture(limit, 2, 2);
        rows[1].comm = None;
        rows[1].completion = RSpaceOperationCompletion::Rejected;
        rows[1].budget_end = 2;
        check(&recording, rows.into())
    };
    comm_source(RefusedEvent::CommSource { row: 1 }).expect("the named row agrees");
    comm_source(RefusedEvent::Start { source: [9; 32] }).expect("a start names no row");
    for limit in [
        RefusedEvent::Refusal { row: 1 },
        RefusedEvent::Attempt {
            row: 1,
            stage: NativeAttemptStage::Comm,
        },
        RefusedEvent::Attempt {
            row: 1,
            stage: NativeAttemptStage::ProduceIntroduction,
        },
        RefusedEvent::CommSource { row: 0 },
        RefusedEvent::CommSource { row: 2 },
    ] {
        assert!(
            matches!(
                comm_source(limit),
                Err(NativeOperationJournalError::Truncation)
            ),
            "{limit:?}"
        );
    }
    let (recording, mut rows) = limited_fixture(
        RefusedEvent::Attempt {
            row: 1,
            stage: NativeAttemptStage::Comm,
        },
        2,
        2,
    );
    rows[1]
        .comm
        .as_mut()
        .expect("the second fixture row has a COMM")
        .observation = None;
    rows[1].completion = RSpaceOperationCompletion::Rejected;
    rows[1].budget_end = 2;
    check(&recording, rows.into()).expect("a source-only COMM agrees with Attempt{row, Comm}");
    let (recording, mut rows) = limited_fixture(
        RefusedEvent::Attempt {
            row: 1,
            stage: NativeAttemptStage::ProduceIntroduction,
        },
        1,
        2,
    );
    rows[1].introduction = None;
    rows[1].comm = None;
    rows[1].completion = RSpaceOperationCompletion::Rejected;
    rows[1].budget_end = 1;
    check(&recording, rows.into()).expect("an absent introduction agrees with Attempt{row, intro}");
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording format F7,
/// M6): lane K 6.1 control `TruncatedPredecessorUnsafe`: a truncated row that the limit does not
/// name cannot be a predecessor of the named row, because the named event is the first refused
/// one.
#[test]
fn truncated_predecessor_of_the_named_row_rejected() {
    let (recording, mut rows) = limited_fixture(
        RefusedEvent::Attempt {
            row: 1,
            stage: NativeAttemptStage::ProduceIntroduction,
        },
        0,
        2,
    );
    rows[0].introduction = None;
    rows[0].completion = RSpaceOperationCompletion::Rejected;
    rows[0].budget_end = 0;
    rows[1].introduction = None;
    rows[1].comm = None;
    rows[1].completion = RSpaceOperationCompletion::Rejected;
    rows[1].budget_start = 0;
    rows[1].budget_end = 0;
    let independent = rows.clone();
    rows[1].footprint = Arc::clone(&rows[0].footprint);
    rows[1].predecessors = Arc::from([0]);
    assert!(matches!(
        check(&recording, rows.into()),
        Err(NativeOperationJournalError::Truncation)
    ));
    check(&recording, independent.into())
        .expect("an unnamed truncated row that is no predecessor of the named row");
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording format F7,
/// L1): a truncated produce row keeps its refusals within its attempt interval, and a refusal
/// after the end of the interval is malformed. Without a refused event the row is malformed.
#[test]
fn truncated_refusal_after_budget_end_rejected() {
    use crate::rust::interpreter::accounting::native_runtime::NativeRefusal;
    use crate::rust::interpreter::accounting::owner_funding::{
        OwnerFundingBinding, OwnerPurseSet, OwnerTable,
    };

    fn no_purse(_: &models::rhoapi::CostSignature) -> Option<OwnerPurseSet> { None }

    let binding = OwnerFundingBinding::new(Default::default(), no_purse, OwnerTable::empty(0));
    let refused = |position: usize, limit: Option<RefusedEvent>| {
        let (mut recording, mut rows) = limited_fixture(RefusedEvent::CommSource { row: 0 }, 1, 1);
        recording.limit = limit;
        rows[0].completion = RSpaceOperationCompletion::Rejected;
        rows[0].refusals = vec![NativeRefusal {
            source: Arc::new(NativeCommSource {
                consume: NativeConsumeSource {
                    channels: Arc::from([[1; 32]]),
                    hash: [8; 32],
                    persistent: false,
                },
                produces: Arc::from([produce(0)]),
                peeks: Arc::from([]),
                repetitions: Arc::from([]),
            }),
            position,
        }]
        .into();
        with_contract(100, [0, 0, 1, 0], |contract| {
            contract.check_operation_journal_with_owners(
                [0; 32],
                &recording,
                rows.into(),
                journal_limits(),
                Some(&binding),
            )
        })
    };
    let named = Some(RefusedEvent::CommSource { row: 0 });
    refused(1, named).expect("a refusal within the interval of a truncated produce row");
    assert!(matches!(
        refused(2, named),
        Err(NativeOperationJournalError::Refusal)
    ));
    assert!(refused(1, None).is_err());
}
