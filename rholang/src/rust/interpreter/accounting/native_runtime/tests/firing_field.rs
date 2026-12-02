//! Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; point 5 and S2 (b)): the firing
//! field and the scope flag of budget V5: the encoder, the decoder and the journal check (rev1
//! :411-440, rev2 section 2 "Per attempt"; lane K section 6.3).

use models::rust::phlo_wire::PhloWireLimits;
use prost::Message;

use super::*;
use crate::rust::interpreter::accounting::authority::{
    cost_signature_to_sig, sig_to_cost_signature, AuthorityByteEventKind,
};
use crate::rust::interpreter::accounting::byte_accounting::ByteCharge;
use crate::rust::interpreter::accounting::byte_receipts::ByteObservation;
use crate::rust::interpreter::accounting::firing::{FiringHolder, FiringPlan};
use crate::rust::interpreter::accounting::native_phlo_rules::{
    NativeAttemptStage, NativeBudgetAttempt, NativeBudgetOccurrence, NativeBudgetTraceError,
    NativeBudgetTraceLimits, OwnerFoldInput,
};
use crate::rust::interpreter::accounting::owner_funding::{
    OwnerFundingBinding, OwnerPurse, OwnerPurseSet, OwnerTable, OwnerTableEntry,
};

fn signature(id: u16) -> CostSignature {
    let [high, low] = id.to_be_bytes();
    sig_to_cost_signature(&Sig::Ground(vec![0xA0, high, low])).expect("a ground signature")
}

fn custody(signature: &CostSignature) -> [u8; 32] {
    cost_signature_to_sig(signature)
        .expect("a canonical signature")
        .lane_hash()
}

/// Holders in ascending custody order, each at the price `price`.
fn holders(count: u16, price: u64) -> Vec<(CostSignature, U256)> {
    let mut holders: Vec<(CostSignature, U256)> = (0..count)
        .map(|id| (signature(id), U256::from_u64(price)))
        .collect();
    holders.sort_by_key(|(signature, _)| custody(signature));
    holders
}

fn field(bound: u64, payer: usize, holders: Vec<(CostSignature, U256)>) -> RecordedFiring {
    RecordedFiring {
        bound,
        payer,
        holders: holders.into(),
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

fn attempt(path: u64, stage: NativeAttemptStage, id: u8) -> NativeBudgetAttempt {
    let kind = match stage {
        NativeAttemptStage::ProduceIntroduction => AuthorityByteEventKind::ProduceIntroduction,
        NativeAttemptStage::ConsumeIntroduction => AuthorityByteEventKind::ConsumeIntroduction,
        NativeAttemptStage::Comm => AuthorityByteEventKind::Comm,
    };
    NativeBudgetAttempt {
        occurrence: NativeBudgetOccurrence {
            session: [0; 32],
            path: fixture_path(path),
            stage,
        },
        observation: observation(id, kind),
        granted: true,
        owner_refused: false,
        restorations: Arc::from([]),
        scope: None,
        firing: None,
    }
}

/// Attempt 0 introduces, attempt 1 is a COMM that starts a firing with `firing`, and attempt 2
/// is an introduction inside the scope of attempt 1.
fn recording(firing: RecordedFiring) -> NativeBudgetRecording {
    let mut comm = attempt(1, NativeAttemptStage::Comm, 1);
    comm.firing = Some(firing);
    let mut scoped = attempt(2, NativeAttemptStage::ProduceIntroduction, 2);
    scoped.scope = Some(1);
    NativeBudgetRecording {
        session: [0; 32],
        attempts: vec![
            attempt(0, NativeAttemptStage::ProduceIntroduction, 0),
            comm,
            scoped,
        ]
        .into(),
        retries: Arc::from([]),
        used: 3,
        paths: fixture_paths(),
        owner_table: Arc::from([]),
        limit: None,
        budget_v5: true,
    }
}

fn wire_limits(field_bytes: usize) -> NativeRecordingWireLimits {
    NativeRecordingWireLimits {
        wire: PhloWireLimits {
            total_bytes: 1 << 22,
            field_bytes,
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

fn decoded_fields(
    bytes: &[u8],
    limits: NativeRecordingWireLimits,
) -> Result<Vec<(Option<usize>, Option<RecordedFiring>)>, InterpreterError> {
    let decoded = decode_native_budget_recording(bytes, limits)?;
    Ok(decoded
        .attempts
        .iter()
        .map(|attempt| (attempt.scope, attempt.firing.clone()))
        .collect())
}

/// The position of the first occurrence of `pattern` in `bytes`.
fn position(bytes: &[u8], pattern: &[u8]) -> usize {
    bytes
        .windows(pattern.len())
        .position(|window| window == pattern)
        .expect("the pattern is encoded")
}

const BOUND: u64 = 0x1122_3344_5566_7788;

/// The tag, the bound and the payer of a firing field with `payer`, as the encoder writes them.
fn field_head(payer: u64) -> Vec<u8> {
    let mut head = Vec::with_capacity(17);
    head.push(1);
    head.extend_from_slice(&BOUND.to_be_bytes());
    head.extend_from_slice(&payer.to_be_bytes());
    head
}

/// Point 5 (rev1 :981): a COMM attempt's firing field, granted or denied, and the scope flag of an
/// attempt in its scope survive the budget V5 round trip.
#[test]
fn comm_attempt_records_the_firing_plan() {
    let limits = wire_limits(1 << 16);
    for granted in [true, false] {
        let mut recorded = recording(field(BOUND, 1, holders(3, 7)));
        let mut attempts = recorded.attempts.to_vec();
        attempts[1].granted = granted;
        if !granted {
            attempts[2].scope = None;
        }
        recorded.attempts = attempts.into();
        let bytes =
            encode_native_budget_recording(&recorded, limits).expect("the recording encodes");
        let fields = decoded_fields(&bytes, limits).expect("the recording decodes");
        let expected: Vec<_> = recorded
            .attempts
            .iter()
            .map(|attempt| (attempt.scope, attempt.firing.clone()))
            .collect();
        assert_eq!(fields, expected, "granted {granted}");
    }
}

/// The bytes that a budget V5 recording with no retries, an empty owner table and no limit writes
/// after its last attempt: the retry count, the owner table count and the limit tag.
const TAIL: usize = 8 + 8 + 1;

/// The bytes of a firing field (rev1 :411-440).
fn field_length(firing: &RecordedFiring) -> usize {
    firing.holders.iter().fold(25, |total, (signature, _)| {
        total + 8 + signature.encoded_len() + 32
    })
}

/// Point 5 (rev1 :983, NC): only a COMM attempt carries a firing field. The encoder refuses one on
/// an introduction, and a field written after an introduction does not decode.
#[test]
fn decoder_rejects_a_firing_field_on_a_non_comm_attempt() {
    let limits = wire_limits(1 << 16);
    let mut recorded = recording(field(BOUND, 0, holders(1, 7)));
    let mut attempts = recorded.attempts.to_vec();
    attempts[0].firing = attempts[1].firing.clone();
    recorded.attempts = attempts.into();
    assert!(encode_native_budget_recording(&recorded, limits).is_err());
    let honest = recording(field(BOUND, 0, holders(1, 7)));
    let mut pair = honest.clone();
    pair.attempts = Arc::from(&honest.attempts[..2]);
    let mut single = honest.clone();
    single.attempts = Arc::from(&honest.attempts[..1]);
    let pair_bytes = encode_native_budget_recording(&pair, limits).expect("two attempts encode");
    let single_bytes =
        encode_native_budget_recording(&single, limits).expect("one attempt encodes");
    assert!(decode_native_budget_recording(&single_bytes, limits).is_ok());
    let length = field_length(honest.attempts[1].firing.as_ref().expect("a field"));
    let field_end = pair_bytes.len() - TAIL;
    let comm_field = &pair_bytes[field_end - length..field_end];
    assert_eq!(comm_field[..17], field_head(0)[..]);
    let introduction_end = single_bytes.len() - TAIL;
    assert_eq!(
        single_bytes[introduction_end - 1],
        0,
        "the introduction has no scope"
    );
    let mut spliced = Vec::with_capacity(single_bytes.len() + length);
    spliced.extend_from_slice(&single_bytes[..introduction_end]);
    spliced.extend_from_slice(comm_field);
    spliced.extend_from_slice(&single_bytes[introduction_end..]);
    assert!(decode_native_budget_recording(&spliced, limits).is_err());
}

/// Point 5 (rev1 :984, NC): the payer is an index into the holders.
#[test]
fn decoder_rejects_a_payer_index_out_of_range() {
    let limits = wire_limits(1 << 16);
    assert!(
        encode_native_budget_recording(&recording(field(BOUND, 2, holders(2, 7))), limits).is_err()
    );
    let honest = recording(field(BOUND, 1, holders(2, 7)));
    let bytes = encode_native_budget_recording(&honest, limits).expect("the recording encodes");
    assert!(decode_native_budget_recording(&bytes, limits).is_ok());
    let payer = position(&bytes, &field_head(1)) + 9;
    let mut forged = bytes.clone();
    forged[payer..payer + 8].copy_from_slice(&2_u64.to_be_bytes());
    assert!(decode_native_budget_recording(&forged, limits).is_err());
    let mut holderless = bytes;
    let count = position(&holderless, &field_head(1)) + 17;
    holderless[count..count + 8].copy_from_slice(&0_u64.to_be_bytes());
    assert!(decode_native_budget_recording(&holderless, limits).is_err());
}

/// L2 (rev2 :1078, P): a plan of 4,097 holders is within `field_bytes / 34` at the recording's
/// field limit of 1,048,576 bytes, so it encodes and decodes.
#[test]
fn firing_plan_with_4097_holders_decodes() {
    let limits = wire_limits(1 << 20);
    let recorded = recording(field(BOUND, 4_096, holders(4_097, 7)));
    let bytes = encode_native_budget_recording(&recorded, limits).expect("the recording encodes");
    let fields = decoded_fields(&bytes, limits).expect("the recording decodes");
    assert_eq!(
        fields[1].1.as_ref().map(|firing| firing.holders.len()),
        Some(4_097)
    );
    assert_eq!(fields[1].1, recorded.attempts[1].firing);
}

/// L2 (rev2 :1079, NC): a plan of more than `field_bytes / 34` holders is malformed for the encoder
/// and for the decoder. The narrow limit admits 16 holders and every other field of the fixture.
#[test]
fn firing_plan_over_field_bytes_per_34_is_malformed() {
    let narrow = wire_limits(34 * 16);
    let wide = wire_limits(1 << 16);
    let recorded = recording(field(BOUND, 0, holders(17, 7)));
    assert!(encode_native_budget_recording(&recorded, narrow).is_err());
    let bytes = encode_native_budget_recording(&recorded, wide).expect("the recording encodes");
    assert!(decode_native_budget_recording(&bytes, wide).is_ok());
    assert!(decode_native_budget_recording(&bytes, narrow).is_err());
    let fitting = recording(field(BOUND, 0, holders(16, 7)));
    let bytes = encode_native_budget_recording(&fitting, narrow).expect("16 holders fit");
    assert!(decode_native_budget_recording(&bytes, narrow).is_ok());
}

/// S2 (b) (rev2 :1085, NC): a scope flag names an earlier granted COMM attempt whose field is a
/// plan. The encoder refuses a flag that names a later attempt, the attempt itself, an
/// introduction, a planless COMM or a denied COMM, and the decoder refuses each such flag.
#[test]
fn decoder_rejects_a_scope_flag_naming_a_later_or_planless_attempt() {
    let limits = wire_limits(1 << 16);
    let honest = recording(field(BOUND, 0, holders(1, 7)));
    let bytes = encode_native_budget_recording(&honest, limits).expect("the recording encodes");
    assert!(decode_native_budget_recording(&bytes, limits).is_ok());
    let flag = bytes.len() - TAIL - 9;
    assert_eq!(bytes[flag], 1, "attempt 2 is in the scope of attempt 1");
    assert_eq!(bytes[flag + 1..flag + 9], 1_u64.to_be_bytes());
    for named in [0_u64, 2, 3] {
        let mut forged = bytes.clone();
        forged[flag + 1..flag + 9].copy_from_slice(&named.to_be_bytes());
        assert!(
            decode_native_budget_recording(&forged, limits).is_err(),
            "a flag naming attempt {named}"
        );
    }
    let mut tag = bytes.clone();
    tag[flag] = 2;
    assert!(decode_native_budget_recording(&tag, limits).is_err());
    for later in [2, 3] {
        let mut forged = honest.clone();
        let mut attempts = forged.attempts.to_vec();
        attempts[2].scope = Some(later);
        forged.attempts = attempts.into();
        assert!(encode_native_budget_recording(&forged, limits).is_err());
    }
    let mut introduction = honest.clone();
    let mut attempts = introduction.attempts.to_vec();
    attempts[2].scope = Some(0);
    introduction.attempts = attempts.into();
    assert!(encode_native_budget_recording(&introduction, limits).is_err());
    let mut planless = honest.clone();
    let mut attempts = planless.attempts.to_vec();
    attempts[1].firing = None;
    planless.attempts = attempts.into();
    assert!(encode_native_budget_recording(&planless, limits).is_err());
    let mut denied = honest;
    let mut attempts = denied.attempts.to_vec();
    attempts[1].granted = false;
    denied.attempts = attempts.into();
    assert!(encode_native_budget_recording(&denied, limits).is_err());
}

fn locate(signature: &CostSignature) -> Option<OwnerPurseSet> {
    if *signature == signature_unlocated() {
        return None;
    }
    let custody = cost_signature_to_sig(signature).ok()?.lane_hash();
    Some(OwnerPurseSet::Single(OwnerPurse {
        custody,
        signature: signature.clone(),
    }))
}

fn signature_unlocated() -> CostSignature { signature(0xEEEE) }

/// The signer of the regions of `authority(1)`: the client of the fold tests, so the attempts
/// have no owner share.
fn client_signature() -> CostSignature {
    sig_to_cost_signature(&Sig::Ground(vec![0])).expect("a ground signature")
}

/// A binding whose table funds the two holders of `holders(2, _)`.
fn binding() -> OwnerFundingBinding {
    let entries: Vec<([u8; 32], OwnerTableEntry)> = holders(2, 0)
        .into_iter()
        .map(|(signature, _)| {
            (custody(&signature), OwnerTableEntry {
                budget: U256::from_u64(1_000),
                funded: false,
            })
        })
        .collect();
    OwnerFundingBinding::new(
        [custody(&client_signature())].into_iter().collect(),
        locate,
        OwnerTable::new(entries, 8).expect("ascending custody within the room"),
    )
}

fn fold(
    binding: Option<&OwnerFundingBinding>,
    recording: &NativeBudgetRecording,
) -> Result<(), NativeBudgetTraceError> {
    with_contract(100, [0, 0, 1, 0], |contract| {
        contract
            .check_budget_evidence(
                recording.session,
                Arc::clone(&recording.attempts),
                config(100, [0, 0, 1, 0]).limits,
                binding.map(|binding| OwnerFoldInput {
                    binding,
                    table: binding.table().clone(),
                }),
            )
            .map(|_| ())
    })
}

/// Point 5 (rev1 :985, NC; rev1 :436-440): the journal check rebuilds the plan with the binding:
/// every holder locates and the custodies ascend strictly. A field on an introduction, a scope
/// flag that names no plan, and a field without owner funding are rejected.
#[test]
fn journal_rejects_unsorted_or_unlocatable_holders() {
    let binding = binding();
    let honest = recording(field(1, 0, holders(2, 0)));
    assert!(
        fold(Some(&binding), &honest).is_ok(),
        "{:?}",
        fold(Some(&binding), &honest)
    );
    let mut unsorted = honest.clone();
    let mut attempts = unsorted.attempts.to_vec();
    let mut descending = holders(2, 0);
    descending.reverse();
    attempts[1].firing = Some(field(1, 0, descending));
    unsorted.attempts = attempts.into();
    assert!(matches!(
        fold(Some(&binding), &unsorted),
        Err(NativeBudgetTraceError::Firing)
    ));
    let mut repeated = honest.clone();
    let mut attempts = repeated.attempts.to_vec();
    let one = holders(1, 0);
    attempts[1].firing = Some(field(1, 0, vec![one[0].clone(), one[0].clone()]));
    repeated.attempts = attempts.into();
    assert!(matches!(
        fold(Some(&binding), &repeated),
        Err(NativeBudgetTraceError::Firing)
    ));
    let mut unlocated = honest.clone();
    let mut attempts = unlocated.attempts.to_vec();
    attempts[1].firing = Some(field(1, 0, vec![(signature_unlocated(), U256::ZERO)]));
    unlocated.attempts = attempts.into();
    assert!(matches!(
        fold(Some(&binding), &unlocated),
        Err(NativeBudgetTraceError::Decision)
    ));
    let mut introduction = honest.clone();
    let mut attempts = introduction.attempts.to_vec();
    attempts[0].firing = attempts[1].firing.clone();
    introduction.attempts = attempts.into();
    assert!(matches!(
        fold(Some(&binding), &introduction),
        Err(NativeBudgetTraceError::Firing)
    ));
    let mut planless_scope = honest.clone();
    let mut attempts = planless_scope.attempts.to_vec();
    attempts[1].firing = None;
    planless_scope.attempts = attempts.into();
    assert!(matches!(
        fold(Some(&binding), &planless_scope),
        Err(NativeBudgetTraceError::Firing)
    ));
    assert!(matches!(
        fold(None, &honest),
        Err(NativeBudgetTraceError::Decision)
    ));
}

/// Added by the ca-canary merge of 2026-11-28 (ruling 5 (b) of 10:32 UTC; step 6; point 5): a
/// locator of the production shape (casper `purse_of`): a signature that is not canonical locates
/// nothing (casper `vault_payer` calls `canonical_cost_signature`, which rejects it), a compound has
/// its lane vault, which carries the compound, and one atom purse for each element, and any other
/// signature is one purse that carries it.
fn canonical_locate(signature: &CostSignature) -> Option<OwnerPurseSet> {
    let canonical =
        crate::rust::interpreter::accounting::authority::canonical_cost_signature(signature)
            .ok()?;
    let lane = cost_signature_to_sig(&canonical).ok()?.lane_hash();
    match canonical.value.as_ref()? {
        models::rhoapi::cost_signature::Value::Compound(compound) => {
            let mut atoms = Vec::with_capacity(compound.elements.len());
            for element in compound.elements.iter() {
                atoms.push(OwnerPurse {
                    custody: cost_signature_to_sig(element).ok()?.lane_hash(),
                    signature: element.clone(),
                });
            }
            Some(OwnerPurseSet::Compound {
                vault: OwnerPurse {
                    custody: lane,
                    signature: canonical,
                },
                atoms: atoms.into(),
            })
        }
        _ => Some(OwnerPurseSet::Single(OwnerPurse {
            custody: lane,
            signature: canonical,
        })),
    }
}

/// Added by the ca-canary merge of 2026-11-28 (ruling 5 (b) of 10:32 UTC): a faulty locator, the
/// control of the test below: the vault of a compound carries its first atom's signature.
fn first_atom_locate(signature: &CostSignature) -> Option<OwnerPurseSet> {
    match canonical_locate(signature)? {
        OwnerPurseSet::Compound { vault, atoms } => Some(OwnerPurseSet::Compound {
            vault: OwnerPurse {
                custody: vault.custody,
                signature: atoms.first()?.signature.clone(),
            },
            atoms,
        }),
        single @ OwnerPurseSet::Single(_) => Some(single),
    }
}

/// Added by the ca-canary merge of 2026-11-28 (ruling 5 (b) of 10:32 UTC): the signature that
/// `firing_plan` records for the purse set of a holder (firing.rs `purse_set_signature`): the
/// purse's, or the vault's of a compound.
fn recorded_signature(purses: &OwnerPurseSet) -> CostSignature {
    match purses {
        OwnerPurseSet::Single(purse) => purse.signature.clone(),
        OwnerPurseSet::Compound { vault, .. } => vault.signature.clone(),
    }
}

/// Added by the ca-canary merge of 2026-11-28 (ruling 5 (b) of 10:32 UTC): the live plan of the
/// purse sets that `locate` gives `signatures`, built as `firing_plan` builds it: each holder is
/// keyed by its purse set, records the set's signature and pays price 2; the first is the payer.
fn live_plan(
    signatures: &[CostSignature],
    locate: fn(&CostSignature) -> Option<OwnerPurseSet>,
) -> FiringPlan {
    let mut holders = std::collections::BTreeMap::new();
    let mut payer = None;
    for signature in signatures {
        let purses = locate(signature).expect("the signature locates");
        let custody = crate::rust::interpreter::accounting::firing::purse_set_key(&purses);
        payer.get_or_insert(custody);
        holders.entry(custody).or_insert_with(|| FiringHolder {
            custody,
            signature: recorded_signature(&purses),
            purses,
            price: U256::from_u64(2),
        });
    }
    FiringPlan {
        bound: 5,
        payer: payer.expect("a plan has a holder"),
        holders: holders.into_values().collect(),
    }
}

fn binding_with(locate: fn(&CostSignature) -> Option<OwnerPurseSet>) -> OwnerFundingBinding {
    OwnerFundingBinding::new(
        [custody(&client_signature())].into_iter().collect(),
        locate,
        OwnerTable::new(Vec::new(), 8).expect("an empty table"),
    )
}

proptest::proptest! {
    #![proptest_config(proptest::prelude::ProptestConfig::with_cases(64))]

    /// Added by the ca-canary merge of 2026-11-28 (ruling 5 (b) of 10:32 UTC; step 6; point 5;
    /// `ForgedPlanRejected`): the fold rebuilds the purses of each recorded holder as
    /// `locate(signature)`, and that equals the live purse set p because `locate(sig(p)) == p` for
    /// the purse sets of the production shape: single keys and canonical compounds of two keys. A
    /// compound whose elements are out of canonical order locates nothing, as in production. So
    /// the field of a live plan rebuilds that plan. Control: under a locator whose compound vault
    /// carries an atom's signature, the rebuild differs.
    #[test]
    fn recorded_plan_rebuilds_the_live_plan_for_located_purse_sets(
        keys in proptest::collection::btree_set(1u16..2_000, 2..6),
        pairs in proptest::collection::vec((0usize..6, 0usize..6, proptest::prelude::any::<bool>()), 1..4),
    ) {
        let keys: Vec<CostSignature> = keys.into_iter().map(signature).collect();
        let mut signatures = keys.clone();
        for (left, right, reversed) in pairs {
            let (left, right) = (&keys[left % keys.len()], &keys[right % keys.len()]);
            if left == right {
                continue;
            }
            let elements = match reversed {
                true => vec![right.clone(), left.clone()],
                false => vec![left.clone(), right.clone()],
            };
            let raw = CostSignature {
                value: Some(models::rhoapi::cost_signature::Value::Compound(
                    models::rhoapi::CostSignatureCompound { elements },
                )),
            };
            let canonical =
                crate::rust::interpreter::accounting::authority::compound_cost_signatures(left, right)
                    .expect("two keys form a canonical compound");
            proptest::prop_assert_eq!(canonical_locate(&raw).is_some(), raw == canonical);
            signatures.push(canonical);
        }
        let compounds = signatures.len() - keys.len();
        for signature in signatures.iter() {
            let purses = canonical_locate(signature).expect("the signature locates");
            proptest::prop_assert_eq!(canonical_locate(&recorded_signature(&purses)), Some(purses));
        }
        let plan = live_plan(&signatures, canonical_locate);
        let field = RecordedFiring::of_plan(&plan).expect("the plan has a field");
        proptest::prop_assert_eq!(field.plan(&binding_with(canonical_locate)).ok(), Some(plan));
        if compounds > 0 {
            let faulty = live_plan(&signatures, first_atom_locate);
            let field = RecordedFiring::of_plan(&faulty).expect("the plan has a field");
            proptest::prop_assert_ne!(field.plan(&binding_with(first_atom_locate)).ok(), Some(faulty));
        }
    }
}
