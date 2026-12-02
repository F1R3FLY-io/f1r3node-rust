// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the evidence limits of
// a run as recorded outcomes (step5-design row 21; recording format F3, F5, F7).
// Added by the ca-canary merge of 2026-11-28 (coordinator 12:45 UTC, item 1; step 5; S5a, round 3
// arbitration F1): the potential parts of an attempt.
use std::collections::BTreeMap;
use std::sync::Arc;

use prost::Message;
use rspace_plus_plus::rspace::rspace_interface::RSpaceOperationCompletion;

use super::operation_sources::{NativeCommSource, NativeOperationSource};
use super::path_trie::PathId;
// Added by the ca-canary merge of 2026-11-28 (ruling 1 of 10:32 UTC; step 6; S3, S4): the tag-3
// link and completion 4 of the journal.
use super::NativeObservationLink;
// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; point 5): the firing field.
use super::RecordedFiring;
use super::{NativeBudgetRecording, NativeOperationRecord, NativeRecordingWireLimits};
// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution; decision 6): only a
// COMM row writes a mask.
use crate::rust::interpreter::accounting::authority::AuthorityByteEventKind;
use crate::rust::interpreter::accounting::byte_receipts::ByteObservation;
use crate::rust::interpreter::accounting::native_phlo_rules::{
    NativeAttemptStage, NativePhloPurseLimits, NativePhloRegionLimits,
};
use crate::rust::interpreter::accounting::owner_funding::OwnerFundingBinding;

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the first event of a
/// run that did not fit the evidence limits. The tags 4 (owner table) and 5 (firing) are withdrawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefusedEvent {
    Start {
        source: [u8; 32],
    },
    Attempt {
        row: usize,
        stage: NativeAttemptStage,
    },
    Refusal {
        row: usize,
    },
    CommSource {
        row: usize,
    },
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the evidence that a
/// run records, by count and by encoded bytes, or the existing evidence limits on it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EvidenceUse {
    pub occurrences: u64,
    pub rows: u64,
    pub sources: u64,
    pub footprint_entries: u64,
    pub predecessor_edges: u64,
    pub path_segments: u64,
    pub restorations: u64,
    pub footprint_bytes: u64,
    pub recording_bytes: u64,
    pub operation_bytes: u64,
    pub log_events: u64,
    pub log_bytes: u64,
    pub regions: u64,
    pub authority_bytes: u64,
    pub purse_bindings: u64,
    pub purse_bytes: u64,
}

fn widen(value: usize) -> u64 { u64::try_from(value).unwrap_or(u64::MAX) }

impl EvidenceUse {
    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): no limit in any
    /// component.
    pub const UNBOUNDED: Self = Self {
        occurrences: u64::MAX,
        rows: u64::MAX,
        sources: u64::MAX,
        footprint_entries: u64::MAX,
        predecessor_edges: u64::MAX,
        path_segments: u64::MAX,
        restorations: u64::MAX,
        footprint_bytes: u64::MAX,
        recording_bytes: u64::MAX,
        operation_bytes: u64::MAX,
        log_events: u64::MAX,
        log_bytes: u64::MAX,
        regions: u64::MAX,
        authority_bytes: u64::MAX,
        purse_bindings: u64::MAX,
        purse_bytes: u64::MAX,
    };

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the existing
    /// evidence limits of an entry (step5-design, S5a, "Limits"): the wire limits of the
    /// recording and its journal, the user-log limits, and the measured region and purse limits.
    /// None of them is a new parameter.
    pub fn limits(
        recording: NativeRecordingWireLimits,
        log_events: usize,
        log_bytes: usize,
        regions: NativePhloRegionLimits,
        purses: NativePhloPurseLimits,
    ) -> Self {
        let field = widen(recording.wire.field_bytes.min(recording.wire.total_bytes));
        Self {
            occurrences: widen(recording.budget.attempts),
            rows: widen(recording.budget.attempts.min(recording.operations)),
            sources: widen(recording.source_entries),
            footprint_entries: widen(recording.footprint_entries),
            predecessor_edges: widen(recording.predecessor_edges),
            path_segments: widen(recording.total_path_segments),
            restorations: widen(recording.budget.attempts),
            footprint_bytes: widen(recording.footprint_bytes),
            recording_bytes: field,
            operation_bytes: field,
            log_events: widen(log_events),
            log_bytes: widen(log_bytes),
            regions: widen(regions.regions),
            authority_bytes: widen(regions.encoded_authority_bytes),
            purse_bindings: widen(purses.bindings),
            purse_bytes: widen(purses.encoded_binding_bytes),
        }
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the sum in every
    /// component, or `None` when one overflows.
    pub fn checked_add(&self, other: &Self) -> Option<Self> {
        Some(Self {
            occurrences: self.occurrences.checked_add(other.occurrences)?,
            rows: self.rows.checked_add(other.rows)?,
            sources: self.sources.checked_add(other.sources)?,
            footprint_entries: self
                .footprint_entries
                .checked_add(other.footprint_entries)?,
            predecessor_edges: self
                .predecessor_edges
                .checked_add(other.predecessor_edges)?,
            path_segments: self.path_segments.checked_add(other.path_segments)?,
            restorations: self.restorations.checked_add(other.restorations)?,
            footprint_bytes: self.footprint_bytes.checked_add(other.footprint_bytes)?,
            recording_bytes: self.recording_bytes.checked_add(other.recording_bytes)?,
            operation_bytes: self.operation_bytes.checked_add(other.operation_bytes)?,
            log_events: self.log_events.checked_add(other.log_events)?,
            log_bytes: self.log_bytes.checked_add(other.log_bytes)?,
            regions: self.regions.checked_add(other.regions)?,
            authority_bytes: self.authority_bytes.checked_add(other.authority_bytes)?,
            purse_bindings: self.purse_bindings.checked_add(other.purse_bindings)?,
            purse_bytes: self.purse_bytes.checked_add(other.purse_bytes)?,
        })
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): whether every
    /// component is within `limits`.
    pub fn fits(&self, limits: &Self) -> bool {
        self.occurrences <= limits.occurrences
            && self.rows <= limits.rows
            && self.sources <= limits.sources
            && self.footprint_entries <= limits.footprint_entries
            && self.predecessor_edges <= limits.predecessor_edges
            && self.path_segments <= limits.path_segments
            && self.restorations <= limits.restorations
            && self.footprint_bytes <= limits.footprint_bytes
            && self.recording_bytes <= limits.recording_bytes
            && self.operation_bytes <= limits.operation_bytes
            && self.log_events <= limits.log_events
            && self.log_bytes <= limits.log_bytes
            && self.regions <= limits.regions
            && self.authority_bytes <= limits.authority_bytes
            && self.purse_bindings <= limits.purse_bindings
            && self.purse_bytes <= limits.purse_bytes
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the admission
    /// test of one event: `used + cost <= limits` in every component, decided before the event
    /// changes any state.
    pub fn admits(&self, cost: &Self, limits: &Self) -> bool {
        self.checked_add(cost).is_some_and(|next| next.fits(limits))
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the bytes of a
/// 32-byte field on the phlo wire, an 8-byte length and the payload.
pub(super) const FIELD32_BYTES: u64 = 40;
/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the bytes of a
/// produce source: channel, hash and the persistence byte.
pub(super) const PRODUCE_SOURCE_BYTES: u64 = 2 * FIELD32_BYTES + 1;
/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the fixed bytes of a
/// COMM source: the consume's count, hash and persistence byte, and the counts of the produces,
/// the peeks and the repetitions.
const COMM_SOURCE_FIXED_BYTES: u64 = 8 + FIELD32_BYTES + 1 + 8 + 8 + 8;
/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the bytes of a
/// repetition: its produce and its count.
const REPETITION_BYTES: u64 = PRODUCE_SOURCE_BYTES + 8;

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the actual evidence
/// a(s) of a COMM source in the journal (wire.rs `write_comm_source`): one entry for the source and
/// one for each channel, produce, peek and repetition.
pub fn comm_source_use(source: &NativeCommSource) -> EvidenceUse {
    let channels = widen(source.consume.channels.len());
    let produces = widen(source.produces.len());
    let peeks = widen(source.peeks.len());
    let repetitions = widen(source.repetitions.len());
    let entries = [channels, produces, peeks, repetitions]
        .into_iter()
        .try_fold(1_u64, u64::checked_add);
    let bytes = channels
        .checked_mul(FIELD32_BYTES)
        .zip(produces.checked_mul(PRODUCE_SOURCE_BYTES))
        .zip(peeks.checked_mul(8))
        .zip(repetitions.checked_mul(REPETITION_BYTES))
        .and_then(|(((channels, produces), peeks), repetitions)| {
            [channels, produces, peeks, repetitions]
                .into_iter()
                .try_fold(COMM_SOURCE_FIXED_BYTES, u64::checked_add)
        });
    EvidenceUse {
        sources: entries.unwrap_or(u64::MAX),
        operation_bytes: bytes.unwrap_or(u64::MAX),
        ..EvidenceUse::default()
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording format F3):
/// the bound B(k) on the COMM source of any candidate of a row whose joins have at most `binds`
/// binds (N2): every channel, produce, peek and repetition count is at most `binds`.
pub fn comm_source_bound(binds: usize) -> EvidenceUse {
    let binds = widen(binds);
    let entries = binds.checked_mul(4).and_then(|count| count.checked_add(1));
    let per_bind = FIELD32_BYTES + PRODUCE_SOURCE_BYTES + 8 + REPETITION_BYTES;
    let bytes = binds
        .checked_mul(per_bind)
        .and_then(|bytes| bytes.checked_add(COMM_SOURCE_FIXED_BYTES));
    EvidenceUse {
        sources: entries.unwrap_or(u64::MAX),
        operation_bytes: bytes.unwrap_or(u64::MAX),
        ..EvidenceUse::default()
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording format F3):
/// the bytes O of a refused COMM beyond its source, its position. The phlo wire writes every
/// position in 8 bytes, so O equals its bound O_max.
pub const REFUSAL_OVERHEAD_BOUND: EvidenceUse = EvidenceUse {
    occurrences: 0,
    rows: 0,
    sources: 0,
    footprint_entries: 0,
    predecessor_edges: 0,
    path_segments: 0,
    restorations: 0,
    footprint_bytes: 0,
    recording_bytes: 0,
    operation_bytes: 8,
    log_events: 0,
    log_bytes: 0,
    regions: 0,
    authority_bytes: 0,
    purse_bindings: 0,
    purse_bytes: 0,
};

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the bytes of an
/// observation in the recording (wire.rs `write_observation`).
// Changed by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution; decision 6): a COMM
// row of budget V5 (`masked`) also writes its data-only mask, an 8-byte length and the payload.
// The function was:
// pub(super) fn observation_bytes(observation: &ByteObservation) -> u64 {
//     let authority = widen(observation.authority.encoded_len());
//     let measurement = match observation.measurement {
//         Some(_) => 25,
//         None => 1,
//     };
//     let legacy = match observation.legacy_amount {
//         Some(_) => 9,
//         None => 1,
//     };
//     (FIELD32_BYTES + 1 + 8 + measurement + legacy).saturating_add(authority)
// }
pub(super) fn observation_bytes(observation: &ByteObservation, masked: bool) -> u64 {
    let authority = widen(observation.authority.encoded_len());
    let measurement = match observation.measurement {
        Some(_) => 25,
        None => 1,
    };
    let legacy = match observation.legacy_amount {
        Some(_) => 9,
        None => 1,
    };
    let data_only = match (masked, observation.kind) {
        (true, AuthorityByteEventKind::Comm) => {
            8_u64.saturating_add(widen(observation.data_only.len()))
        }
        _ => 0,
    };
    (FIELD32_BYTES + 1 + 8 + measurement + legacy)
        .saturating_add(authority)
        .saturating_add(data_only)
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the number of
/// segments of `path` after its longest common prefix with `previous`, which the path delta of
/// the wire writes (wire.rs `write_path_delta`).
pub(super) fn new_segments(path: &[(u64, u64)], previous: Option<&[(u64, u64)]>) -> u64 {
    let shared = match previous {
        Some(previous) => path
            .iter()
            .zip(previous)
            .take_while(|(left, right)| left == right)
            .count(),
        None => 0,
    };
    widen(path.len() - shared)
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the bytes of an
/// occurrence whose path delta writes `segments` new segments: the session, the delta and the
/// stage.
pub(super) fn occurrence_bytes(segments: u64) -> u64 {
    (FIELD32_BYTES + 16 + 1).saturating_add(segments.saturating_mul(16))
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the bytes that a
/// published link adds to its journal row beyond the field tag, which the row's start counts: the
/// index of an introduction link, and the link tag and index of a COMM.
pub(super) fn link_bytes(stage: NativeAttemptStage) -> u64 {
    match stage {
        NativeAttemptStage::Comm => 9,
        NativeAttemptStage::ProduceIntroduction | NativeAttemptStage::ConsumeIntroduction => 8,
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the evidence of a
/// row's start: the row, its path, its source entries (a consume's peeks at their bound, one per
/// channel, because the peeks are observed after the start), its footprint and its predecessor
/// edges, and its journal bytes without its links and COMM sources (wire.rs
/// `encode_native_operation_journal`).
pub(super) fn start_use(
    source: &NativeOperationSource,
    footprint: &[Arc<[u8]>],
    predecessors: usize,
) -> EvidenceUse {
    let (entries, source_bytes) = match source {
        NativeOperationSource::Produce(_) => (1, 1 + 81 + 1),
        NativeOperationSource::Consume(consume) => {
            let channels = widen(consume.channels.len());
            (
                channels.saturating_mul(2).saturating_add(1),
                channels.saturating_mul(48).saturating_add(1 + 49 + 9),
            )
        }
    };
    let footprint_bytes = footprint.iter().fold(0_u64, |total, channel| {
        total.saturating_add(widen(channel.len()))
    });
    let footprint_wire = widen(footprint.len())
        .saturating_mul(8)
        .saturating_add(8)
        .saturating_add(footprint_bytes);
    let predecessors = widen(predecessors);
    EvidenceUse {
        rows: 1,
        path_segments: 1,
        sources: entries,
        footprint_entries: widen(footprint.len()),
        predecessor_edges: predecessors,
        footprint_bytes,
        operation_bytes: (40_u64 + 32 + 1 + 1 + 8 + 1 + 16 + 8)
            .saturating_add(source_bytes)
            .saturating_add(footprint_wire)
            .saturating_add(predecessors.saturating_mul(8)),
        ..EvidenceUse::default()
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S2 (b)): the bytes of an attempt's
/// scope flag in budget V5: the tag, and the index of the firing's COMM attempt in a scope.
pub(super) fn scope_bytes(scope: Option<usize>) -> u64 {
    match scope {
        Some(_) => 9,
        None => 1,
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; point 5): the bytes of the firing
/// field of an attempt at `stage` in budget V5 (rev1 :411-440): none outside the COMM stage; at the
/// COMM stage the tag, and with a plan its bound, payer and holder count, then each holder's framed
/// signature and its 32-byte price.
pub(super) fn firing_bytes(stage: NativeAttemptStage, firing: Option<&RecordedFiring>) -> u64 {
    match (stage, firing) {
        (NativeAttemptStage::Comm, Some(firing)) => {
            firing.holders.iter().fold(25_u64, |total, (signature, _)| {
                total
                    .saturating_add(8 + 32)
                    .saturating_add(widen(signature.encoded_len()))
            })
        }
        (NativeAttemptStage::Comm, None) => 1,
        (NativeAttemptStage::ProduceIntroduction | NativeAttemptStage::ConsumeIntroduction, _) => 0,
    }
}

/// Added by the ca-canary merge of 2026-11-28 (ruling 1 of 10:32 UTC; step 6; S3): the firing
/// index that completion 4 writes after its tag, a fixed u64. The introduction of a deferral row
/// is tested with it, and adds it when it is granted, because only a granted introduction
/// completes the row `Deferred`.
pub(super) fn deferred_completion_use() -> EvidenceUse {
    EvidenceUse {
        operation_bytes: 8,
        ..EvidenceUse::default()
    }
}

/// Added by the ca-canary merge of 2026-11-28 (ruling 1 of 10:32 UTC; step 6; S4): the index of
/// the deferral row that introduction tag 3 writes after its tag, a fixed u64. The start of the
/// run of a deferred operation counts it.
pub(super) fn precharged_link_use() -> EvidenceUse {
    EvidenceUse {
        operation_bytes: 8,
        ..EvidenceUse::default()
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the evidence of an
/// attempt whose occurrence writes `segments` new path segments: its occurrence, its observation,
/// its decision byte and its restorations in the recording, and its link in the journal.
pub(super) fn attempt_use(
    segments: u64,
    stage: NativeAttemptStage,
    observation: &ByteObservation,
    restorations: &[Arc<ByteObservation>],
    // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S2 (b), point 5): the scope
    // flag and the firing field of the attempt.
    scope: Option<usize>,
    firing: Option<&RecordedFiring>,
    // Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution; decision 6): the
    // version flag of the recording, under which a COMM row writes its mask.
    masked: bool,
) -> EvidenceUse {
    // Changed by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution; decision 6): the
    // bytes of each observation follow the version flag. It was:
    // let restoration_bytes = restorations.iter().fold(8_u64, |total, restoration| {
    //     total.saturating_add(observation_bytes(restoration))
    // });
    let restoration_bytes = restorations.iter().fold(8_u64, |total, restoration| {
        total.saturating_add(observation_bytes(restoration, masked))
    });
    EvidenceUse {
        occurrences: 1,
        path_segments: segments,
        restorations: widen(restorations.len()),
        // Changed by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution; decision 6).
        // The observation term was: `.saturating_add(observation_bytes(observation))`.
        recording_bytes: occurrence_bytes(segments)
            .saturating_add(observation_bytes(observation, masked))
            .saturating_add(1)
            // Changed by the ca-canary merge of 2026-11-25 (DR-140; step 6; S2 (b), point 5): the
            // scope flag and the firing field follow the restorations. It was:
            // .saturating_add(restoration_bytes),
            .saturating_add(restoration_bytes)
            .saturating_add(scope_bytes(scope))
            .saturating_add(firing_bytes(stage, firing)),
        operation_bytes: link_bytes(stage),
        ..EvidenceUse::default()
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the evidence of a
/// retry whose occurrence writes `segments` new path segments: its occurrence, its observation
/// and its two indices in the recording, and its link in the journal.
// Changed by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution; decision 6): the
// retry takes the version flag of its recording. The signature was:
// pub(super) fn retry_use(
//     segments: u64,
//     stage: NativeAttemptStage,
//     observation: &ByteObservation,
// ) -> EvidenceUse {
pub(super) fn retry_use(
    segments: u64,
    stage: NativeAttemptStage,
    observation: &ByteObservation,
    masked: bool,
) -> EvidenceUse {
    EvidenceUse {
        occurrences: 1,
        path_segments: segments,
        // Changed by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution; decision 6).
        // The observation term was: `.saturating_add(observation_bytes(observation))`.
        recording_bytes: occurrence_bytes(segments)
            .saturating_add(observation_bytes(observation, masked))
            .saturating_add(16),
        operation_bytes: link_bytes(stage),
        ..EvidenceUse::default()
    }
}

/// Added by the ca-canary merge of 2026-11-28 (coordinator 12:45 UTC, item 1; step 5; S5a, round 3
/// arbitration F1): the regions of the granted attempts so far, by instance identity, in the
/// order of the recording. `true` marks a client region, which binds a purse (`locate_purses`).
/// `false` marks a region that the client filter of the demand leaves out
/// (`region_demands_filtered`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct RegionBindings(BTreeMap<[u8; 32], bool>);

/// Added by the ca-canary merge of 2026-11-28 (coordinator 12:45 UTC, item 1; step 5; S5a, F1): the
/// potential parts of an attempt, and the regions that its grant adds to the bindings.
#[derive(Debug)]
pub(super) struct PotentialParts {
    pub(super) cost: EvidenceUse,
    added: Vec<([u8; 32], bool)>,
}

impl RegionBindings {
    /// Added by the ca-canary merge of 2026-11-28 (coordinator 12:45 UTC, item 1; step 5; S5a,
    /// F1): adds the regions of a granted attempt.
    pub(super) fn grant(&mut self, potential: PotentialParts) { self.0.extend(potential.added); }
}

/// Added by the ca-canary merge of 2026-11-28 (coordinator 12:45 UTC, item 1; step 5; S5a, round 3
/// arbitration F1): the potential parts of an attempt with `observation`. Play tests them when it
/// admits the attempt and adds them only when it grants the attempt, because the measurement of
/// casper reads only the granted rows. They are the regions and the encoded authority bytes of the
/// attempt (`region_demands_filtered`), and the purse bindings and binding bytes of its client
/// regions that `bindings` does not hold yet (`locate_purses`). A region is a client region when
/// `owner` is absent or does not own it (casper `keeps_client_region`). `None` when a region
/// fails a shape check that the count needs (identity length, canonical order, signature, client
/// test, signature channel), or a sum overflows; the attempt then does not fit.
pub(super) fn potential_use(
    observation: &ByteObservation,
    owner: Option<&OwnerFundingBinding>,
    bindings: &RegionBindings,
) -> Option<PotentialParts> {
    let regions = &observation.authority.regions;
    let mut added = Vec::new();
    let mut purse_bindings = 0_u64;
    let mut purse_bytes = 0_u64;
    let mut previous: Option<&[u8]> = None;
    for region in regions {
        let identity: [u8; 32] = region.instance_id.as_slice().try_into().ok()?;
        if previous.is_some_and(|prior| prior >= region.instance_id.as_slice()) {
            return None;
        }
        previous = Some(region.instance_id.as_slice());
        if bindings.0.contains_key(&identity) {
            continue;
        }
        let client = match owner {
            Some(binding) => !binding.is_owner_region(region).ok()?,
            None => true,
        };
        if client {
            let signature = region.signature.as_ref()?;
            let bytes = NativePhloPurseLimits::binding_bytes(signature).ok()?;
            purse_bindings = purse_bindings.checked_add(1)?;
            purse_bytes = purse_bytes.checked_add(widen(bytes))?;
        }
        added.push((identity, client));
    }
    Some(PotentialParts {
        cost: EvidenceUse {
            regions: widen(regions.len()),
            authority_bytes: widen(observation.authority.encoded_len()),
            purse_bindings,
            purse_bytes,
            ..EvidenceUse::default()
        },
        added,
    })
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a, M5):
/// the evidence of a decoded record, with each event at the cost that play admitted it at: the
/// start of each row, each COMM source, each refused COMM with its source and O, each attempt
/// with its path delta from the attempt before it, and each retry with its delta from the retry
/// before it (the first retry counts its whole path, as play does). `None` when a sum overflows
/// or a path is not in the trie of the record.
/// Changed by the ca-canary merge of 2026-11-28 (coordinator 12:45 UTC, item 1; step 5; S5a, F1):
/// each granted attempt also adds its potential parts in the order of the recording, with the
/// client regions of `owner`, and the regions that the record binds come with the sum. A granted
/// attempt whose potential parts are `None` makes the sum `None`. It was:
/// `recorded_use(recording, operations) -> Option<EvidenceUse>`.
pub(super) fn recorded_use(
    recording: &NativeBudgetRecording,
    operations: &[NativeOperationRecord],
    owner: Option<&OwnerFundingBinding>,
) -> Option<(EvidenceUse, RegionBindings)> {
    let paths = &recording.paths;
    let segments = |path: PathId, previous: Option<PathId>| -> Option<u64> {
        let shared = match previous {
            Some(previous) => paths.lcp_depth(path, previous).ok()?,
            None => 0,
        };
        path.depth().checked_sub(shared).map(widen)
    };
    let mut used = EvidenceUse::default();
    for row in operations {
        used = used.checked_add(&start_use(
            &row.source,
            &row.footprint,
            row.predecessors.len(),
        ))?;
        if let Some(comm) = row.comm.as_ref() {
            used = used.checked_add(&comm_source_use(&comm.source))?;
        }
        for refusal in row.refusals.iter() {
            used = used
                .checked_add(&comm_source_use(&refusal.source))?
                .checked_add(&REFUSAL_OVERHEAD_BOUND)?;
        }
        // Added by the ca-canary merge of 2026-11-28 (ruling 1 of 10:32 UTC; step 6; S3, S4): the
        // deferral-row index of introduction tag 3 and the firing index of completion 4.
        if let Some(NativeObservationLink::Precharged(_)) = row.introduction {
            used = used.checked_add(&precharged_link_use())?;
        }
        if let RSpaceOperationCompletion::Deferred { .. } = row.completion {
            used = used.checked_add(&deferred_completion_use())?;
        }
    }
    // Added by the ca-canary merge of 2026-11-28 (coordinator 12:45 UTC, item 1; step 5; S5a, F1).
    let mut bindings = RegionBindings::default();
    let mut previous = None;
    for attempt in recording.attempts.iter() {
        let path = attempt.occurrence.path;
        used = used.checked_add(&attempt_use(
            segments(path, previous)?,
            attempt.occurrence.stage,
            &attempt.observation,
            &attempt.restorations,
            // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S2 (b), point 5).
            attempt.scope,
            attempt.firing.as_ref(),
            // Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution; decision 6).
            recording.budget_v5,
        ))?;
        // Added by the ca-canary merge of 2026-11-28 (coordinator 12:45 UTC, item 1; step 5; S5a,
        // F1): the potential parts of a granted attempt.
        if attempt.granted {
            let potential = potential_use(&attempt.observation, owner, &bindings)?;
            used = used.checked_add(&potential.cost)?;
            bindings.grant(potential);
        }
        previous = Some(path);
    }
    let mut previous = None;
    for retry in recording.retries.iter() {
        let path = retry.occurrence.path;
        // Changed by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution; decision 6):
        // the retry takes the version flag of the recording. It was:
        // used = used.checked_add(&retry_use(
        //     segments(path, previous)?,
        //     retry.occurrence.stage,
        //     &retry.observation,
        // ))?;
        used = used.checked_add(&retry_use(
            segments(path, previous)?,
            retry.occurrence.stage,
            &retry.observation,
            recording.budget_v5,
        ))?;
        previous = Some(path);
    }
    // Changed by the ca-canary merge of 2026-11-28 (coordinator 12:45 UTC, item 1; step 5; S5a,
    // F1): the regions that the record binds come with the sum. It was:
    // Some(used)
    Some((used, bindings))
}

#[cfg(test)]
#[path = "tests/evidence.rs"]
mod tests;
