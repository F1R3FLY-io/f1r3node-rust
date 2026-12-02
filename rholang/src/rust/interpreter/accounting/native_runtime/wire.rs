use std::sync::Arc;

// Changed by G3 (DR-135, S4): the owner table carries prost signatures.
// use models::rhoapi::CostAuthority;
use models::rhoapi::{CostAuthority, CostSignature};
use models::rust::phlo_wire::{PhloWireDecoder, PhloWireEncoder, PhloWireLimits};
use prost::Message;
use rspace_plus_plus::rspace::rspace_interface::RSpaceOperationCompletion;
use shared::rust::u256::U256;

use super::path_trie::{NativePathTrie, PathId};
use super::recording::recording_error;
// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; point 5): the firing field.
use super::RecordedFiring;
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a).
use super::RefusedEvent;
// Changed by G3 (DR-135, S4): a journal row carries its refused COMMs.
// use super::{
//     ByteObservation, InterpreterError, NativeBudgetRecording, NativeBudgetRetry, NativeCommRecord,
//     NativeCommSource, NativeConsumeSource, NativeObservationLink, NativeOperationOccurrence,
//     NativeOperationRecord, NativeOperationSource, NativeProduceSource,
// };
use super::{
    ByteObservation, InterpreterError, NativeBudgetRecording, NativeBudgetRetry, NativeCommRecord,
    NativeCommSource, NativeConsumeSource, NativeObservationLink, NativeOperationOccurrence,
    NativeOperationRecord, NativeOperationSource, NativeProduceSource, NativeRefusal,
};
// Changed by G3 (DR-135, S4): the owner table holds canonical signatures.
// use crate::rust::interpreter::accounting::authority::AuthorityByteEventKind;
use crate::rust::interpreter::accounting::authority::{
    canonical_cost_signature, AuthorityByteEventKind,
};
use crate::rust::interpreter::accounting::byte_accounting::ByteCharge;
// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution): the canonical form
// of a data-only mask.
use crate::rust::interpreter::accounting::byte_receipts::canonical_data_only;
use crate::rust::interpreter::accounting::native_phlo_rules::{
    NativeAttemptStage, NativeBudgetAttempt, NativeBudgetOccurrence, NativeBudgetTraceLimits,
};
// Added by G3 (DR-135, S4).
use crate::rust::interpreter::accounting::owner_funding::OwnerTableEntry;

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the decoder refuses budget
// recordings of versions 1-3 (D5), so their domains serve only the tests that prove the refusal.
#[cfg(test)]
const BUDGET_DOMAIN: &[u8] = b"f1r3node:native-budget-recording:v1";
const JOURNAL_DOMAIN: &[u8] = b"f1r3node:native-operation-journal:v1";
// Changed by the dev merge of 2026-11-18 (DR-138 item 22): test-only (D5).
#[cfg(test)]
const BUDGET_DOMAIN_V2: &[u8] = b"f1r3node:native-budget-recording:v2";
const JOURNAL_DOMAIN_V2: &[u8] = b"f1r3node:native-operation-journal:v2";
/// Added by G3 (DR-135, S4): version 3 of the budget recording adds the
/// decision byte 2 (owner refused) and the owner table after the retries.
///
/// Changed by the dev merge of 2026-11-18 (DR-138 item 22): test-only (D5).
#[cfg(test)]
const BUDGET_DOMAIN_V3: &[u8] = b"f1r3node:native-budget-recording:v3";
/// Added by the dev merge of 2026-11-18 (DR-138 item 22): version 4 of the budget
/// recording stores each owner budget as a 32-byte word (D1, red-team R4). Its layout is that of
/// version 3 otherwise.
const BUDGET_DOMAIN_V4: &[u8] = b"f1r3node:native-budget-recording:v4";
/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): version 5 of the budget
/// recording appends `limit` after the owner table: u8 0 for none, or u8 1, a `RefusedEvent` tag
/// and its payload (tag 0 Start: the 32-byte source digest; 1 Attempt: the row and the stage; 2
/// Refusal and 3 CommSource: the row). The tags 4 (owner table) and 5 (firing) are withdrawn.
const BUDGET_DOMAIN_V5: &[u8] = b"f1r3node:native-budget-recording:v5";
/// Added by G3 (DR-135, S4): version 3 of the operation journal adds the
/// refused COMMs of each row after its COMM field.
const JOURNAL_DOMAIN_V3: &[u8] = b"f1r3node:native-operation-journal:v3";
/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5; recording format F6):
/// version 4 of the operation journal adds the completion tag 3, `NativeStored`. Its layout is
/// that of version 3 otherwise.
const JOURNAL_DOMAIN_V4: &[u8] = b"f1r3node:native-operation-journal:v4";

/// Added by G3 (DR-135, S4): the version of a decoded recording or journal.
/// Version 1 encodes full paths. Versions 2 and 3 encode path deltas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WireVersion {
    V1,
    V2,
    V3,
    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5; recording format
    /// F6): version 4 of the journal, which encodes path deltas. No budget recording has it.
    V4,
}

impl WireVersion {
    fn delta(self) -> bool { self != Self::V1 }
}

#[derive(Clone, Copy, Debug)]
pub struct NativeRecordingWireLimits {
    pub wire: PhloWireLimits,
    pub budget: NativeBudgetTraceLimits,
    pub operations: usize,
    pub source_entries: usize,
    pub footprint_entries: usize,
    pub footprint_bytes: usize,
    pub predecessor_edges: usize,
    /// The limit on the new path segments Σ s_i of a recording and its
    /// journal together, which bounds the nodes of their path trie (C7b,
    /// DR-86).
    pub total_path_segments: usize,
}

fn malformed() -> InterpreterError { recording_error("invalid native recording wire") }

fn length(value: usize) -> Result<u64, InterpreterError> {
    u64::try_from(value).map_err(|_| malformed())
}

fn bounded_count(value: u64, maximum: usize) -> Result<usize, InterpreterError> {
    usize::try_from(value)
        .ok()
        .filter(|count| *count <= maximum)
        .ok_or_else(malformed)
}

struct Writer {
    wire: PhloWireEncoder,
}

impl Writer {
    fn u8(&mut self, value: u8) -> Result<(), InterpreterError> {
        self.wire.u8(value).map_err(|_| malformed())
    }

    fn u64(&mut self, value: u64) -> Result<(), InterpreterError> {
        self.wire.u64(value).map_err(|_| malformed())
    }

    fn bytes(&mut self, value: &[u8]) -> Result<(), InterpreterError> {
        self.wire.bytes(value).map_err(|_| malformed())
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; point 5): a 32-byte big-endian
    /// word.
    fn u256(&mut self, value: U256) -> Result<(), InterpreterError> {
        self.wire.u256(value).map_err(|_| malformed())
    }

    fn finish(self) -> Vec<u8> { self.wire.into_bytes() }
}

struct Reader<'a> {
    wire: PhloWireDecoder<'a>,
}

impl<'a> Reader<'a> {
    fn new(input: &'a [u8], limits: PhloWireLimits) -> Result<Self, InterpreterError> {
        if input.len() > limits.total_bytes {
            return Err(malformed());
        }
        Ok(Self {
            wire: PhloWireDecoder::new(input, limits).map_err(|_| malformed())?,
        })
    }

    fn u8(&mut self) -> Result<u8, InterpreterError> { self.wire.u8().map_err(|_| malformed()) }

    fn u64(&mut self) -> Result<u64, InterpreterError> { self.wire.u64().map_err(|_| malformed()) }

    fn bytes(&mut self) -> Result<&'a [u8], InterpreterError> {
        self.wire.bytes().map_err(|_| malformed())
    }

    fn fixed32(&mut self) -> Result<[u8; 32], InterpreterError> {
        let bytes = self.bytes()?;
        bytes.try_into().map_err(|_| malformed())
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; point 5): a 32-byte big-endian
    /// word.
    fn u256(&mut self) -> Result<U256, InterpreterError> {
        self.wire.u256().map_err(|_| malformed())
    }

    fn finish(self) -> Result<(), InterpreterError> { self.wire.finish().map_err(|_| malformed()) }
}

fn stage_tag(stage: NativeAttemptStage) -> u8 {
    match stage {
        NativeAttemptStage::ProduceIntroduction => 0,
        NativeAttemptStage::ConsumeIntroduction => 1,
        NativeAttemptStage::Comm => 2,
    }
}

fn stage(value: u8) -> Result<NativeAttemptStage, InterpreterError> {
    match value {
        0 => Ok(NativeAttemptStage::ProduceIntroduction),
        1 => Ok(NativeAttemptStage::ConsumeIntroduction),
        2 => Ok(NativeAttemptStage::Comm),
        _ => Err(malformed()),
    }
}

fn kind(value: NativeAttemptStage) -> AuthorityByteEventKind {
    match value {
        NativeAttemptStage::ProduceIntroduction => AuthorityByteEventKind::ProduceIntroduction,
        NativeAttemptStage::ConsumeIntroduction => AuthorityByteEventKind::ConsumeIntroduction,
        NativeAttemptStage::Comm => AuthorityByteEventKind::Comm,
    }
}

#[cfg(test)]
fn write_path(
    wire: &mut Writer,
    path: &[(u64, u64)],
    maximum: usize,
) -> Result<(), InterpreterError> {
    if path.len() > maximum {
        return Err(malformed());
    }
    wire.u64(length(path.len())?)?;
    for &(left, right) in path {
        wire.u64(left)?;
        wire.u64(right)?;
    }
    Ok(())
}

// Changed by C7b (DR-86): a path decodes into the trie. Its segments are
// admitted against the Σ s_i limit before any node is allocated.
// fn read_path(wire: &mut Reader<'_>, maximum: usize) -> Result<Vec<(u64, u64)>, InterpreterError> {
//     let count = bounded_count(wire.u64()?, maximum)?;
//     let mut path = reserve_vec(count, wire.host)?;
//     for _ in 0..count {
//         path.push((wire.u64()?, wire.u64()?));
//     }
//     Ok(path)
// }
fn read_path(
    wire: &mut Reader<'_>,
    paths: &mut NativePathTrie,
    maximum: usize,
    total: usize,
) -> Result<PathId, InterpreterError> {
    let count = bounded_count(wire.u64()?, maximum)?;
    if !paths.admit(count, total) {
        return Err(malformed());
    }
    let mut node = PathId::ROOT;
    for _ in 0..count {
        node = paths.child(node, (wire.u64()?, wire.u64()?))?;
    }
    Ok(node)
}

// Changed by C7b (DR-86): the delta encoder reads both paths from the trie.
// The longest common prefix comes from the jump table, so the bytes equal
// those of the segment encoder, which stays as the test oracle.
fn write_path_delta(
    wire: &mut Writer,
    paths: &NativePathTrie,
    path: PathId,
    previous: PathId,
    maximum: usize,
) -> Result<(), InterpreterError> {
    if path.depth() > maximum || !paths.contains(path) || !paths.contains(previous) {
        return Err(malformed());
    }
    let prefix = paths.lcp_depth(path, previous)?;
    let suffix = paths.suffix(path, prefix)?;
    wire.u64(length(prefix)?)?;
    wire.u64(length(suffix.len())?)?;
    for (left, right) in suffix {
        wire.u64(left)?;
        wire.u64(right)?;
    }
    Ok(())
}

#[cfg(test)]
fn write_path_delta_segments(
    wire: &mut Writer,
    path: &[(u64, u64)],
    previous: &[(u64, u64)],
    maximum: usize,
) -> Result<(), InterpreterError> {
    if path.len() > maximum {
        return Err(malformed());
    }
    let shared = path.len().min(previous.len());
    let mut prefix = 0;
    while prefix < shared {
        let end = prefix.saturating_add(16).min(shared);
        while prefix < end && path[prefix] == previous[prefix] {
            prefix += 1;
        }
        if prefix != end {
            break;
        }
    }
    wire.u64(length(prefix)?)?;
    wire.u64(length(path.len() - prefix)?)?;
    for &(left, right) in &path[prefix..] {
        wire.u64(left)?;
        wire.u64(right)?;
    }
    Ok(())
}

// Changed by C7b (DR-86): the delta decoder interns the suffix below the
// ancestor of the previous path at the prefix depth. The suffix length is
// admitted against the Σ s_i limit before any node is allocated, and the
// canonical-prefix check reads the first suffix segment before its node is
// created.
// fn read_path_delta(
//     wire: &mut Reader<'_>,
//     previous: &[(u64, u64)],
//     maximum: usize,
// ) -> Result<Vec<(u64, u64)>, InterpreterError> {
//     let prefix = bounded_count(wire.u64()?, previous.len().min(maximum))?;
//     let suffix = bounded_count(wire.u64()?, maximum - prefix)?;
//     let mut path = reserve_vec(prefix + suffix, wire.host)?;
//     work(wire.host, HostWorkDimension::VerificationOperations, prefix)?;
//     work(
//         wire.host,
//         HostWorkDimension::VerificationBytes,
//         prefix
//             .checked_mul(16)
//             .ok_or(InterpreterError::HostWorkRejected)?,
//     )?;
//     path.extend_from_slice(&previous[..prefix]);
//     for _ in 0..suffix {
//         path.push((wire.u64()?, wire.u64()?));
//     }
//     if suffix != 0 && prefix < previous.len() && path[prefix] == previous[prefix] {
//         return Err(malformed());
//     }
//     Ok(path)
// }
fn read_path_delta(
    wire: &mut Reader<'_>,
    paths: &mut NativePathTrie,
    previous: PathId,
    maximum: usize,
    total: usize,
) -> Result<PathId, InterpreterError> {
    let prefix = bounded_count(wire.u64()?, previous.depth().min(maximum))?;
    let suffix = bounded_count(wire.u64()?, maximum - prefix)?;
    if !paths.admit(suffix, total) {
        return Err(malformed());
    }
    let mut node = paths.ancestor(previous, prefix)?;
    for index in 0..suffix {
        let segment = (wire.u64()?, wire.u64()?);
        if index == 0 && prefix < previous.depth() {
            let next = paths.ancestor(previous, prefix + 1)?;
            if paths.last_segment(next) == Some(segment) {
                return Err(malformed());
            }
        }
        node = paths.child(node, segment)?;
    }
    Ok(node)
}

#[cfg(test)]
fn write_occurrence(
    wire: &mut Writer,
    paths: &NativePathTrie,
    occurrence: &NativeBudgetOccurrence,
    limits: NativeBudgetTraceLimits,
) -> Result<(), InterpreterError> {
    wire.bytes(&occurrence.session)?;
    write_path(wire, &paths.segments(occurrence.path), limits.path_segments)?;
    wire.u8(stage_tag(occurrence.stage))
}

fn read_occurrence(
    wire: &mut Reader<'_>,
    paths: &mut NativePathTrie,
    limits: NativeRecordingWireLimits,
) -> Result<NativeBudgetOccurrence, InterpreterError> {
    Ok(NativeBudgetOccurrence {
        session: wire.fixed32()?,
        path: read_path(
            wire,
            paths,
            limits.budget.path_segments,
            limits.total_path_segments,
        )?,
        stage: stage(wire.u8()?)?,
    })
}

fn write_occurrence_delta(
    wire: &mut Writer,
    paths: &NativePathTrie,
    occurrence: &NativeBudgetOccurrence,
    previous: PathId,
    limits: NativeBudgetTraceLimits,
) -> Result<(), InterpreterError> {
    wire.bytes(&occurrence.session)?;
    write_path_delta(wire, paths, occurrence.path, previous, limits.path_segments)?;
    wire.u8(stage_tag(occurrence.stage))
}

fn read_occurrence_delta(
    wire: &mut Reader<'_>,
    paths: &mut NativePathTrie,
    previous: PathId,
    limits: NativeRecordingWireLimits,
) -> Result<NativeBudgetOccurrence, InterpreterError> {
    Ok(NativeBudgetOccurrence {
        session: wire.fixed32()?,
        path: read_path_delta(
            wire,
            paths,
            previous,
            limits.budget.path_segments,
            limits.total_path_segments,
        )?,
        stage: stage(wire.u8()?)?,
    })
}

// Changed by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution; decision 6): the
// writer takes the version flag `masked` of budget V5 and writes the data-only mask of a COMM
// row under it. The signature was:
// fn write_observation(
//     wire: &mut Writer,
//     observation: &ByteObservation,
// ) -> Result<(), InterpreterError> {
fn write_observation(
    wire: &mut Writer,
    observation: &ByteObservation,
    masked: bool,
) -> Result<(), InterpreterError> {
    wire.bytes(&observation.event_id)?;
    wire.u8(stage_tag(observation.kind.into()))?;
    wire.bytes(&observation.authority.encode_to_vec())?;
    match observation.measurement {
        Some(charge) => {
            wire.u8(1)?;
            wire.u64(charge.introduction_bytes)?;
            wire.u64(charge.transfer_bytes)?;
            wire.u64(charge.trace_bytes)?;
        }
        None => wire.u8(0)?,
    }
    match observation.legacy_amount {
        Some(amount) => {
            wire.u8(1)?;
            wire.u64(amount)?;
        }
        None => wire.u8(0)?,
    }
    // Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution; decision 6): the
    // canonical mask of a COMM row in budget V5, as its length and its bytes. Every other row,
    // and every row of an earlier version, must hold an empty mask.
    match (masked, observation.kind) {
        (true, AuthorityByteEventKind::Comm) => {
            if !canonical_data_only(&observation.data_only, observation.authority.regions.len()) {
                return Err(malformed());
            }
            wire.bytes(&observation.data_only)?;
        }
        _ if !observation.data_only.is_empty() => return Err(malformed()),
        _ => {}
    }
    Ok(())
}

// Changed by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution; decision 6): the
// reader takes the version flag `masked` and reads the mask of a COMM row only under it, so a
// version 4 row decodes with an empty mask. The signature was:
// fn read_observation(wire: &mut Reader<'_>) -> Result<Arc<ByteObservation>, InterpreterError> {
fn read_observation(
    wire: &mut Reader<'_>,
    masked: bool,
) -> Result<Arc<ByteObservation>, InterpreterError> {
    let event_id = wire.fixed32()?;
    let kind = kind(stage(wire.u8()?)?);
    let authority_bytes = wire.bytes()?;
    let authority = CostAuthority::decode(authority_bytes).map_err(|_| malformed())?;
    if authority.encoded_len() != authority_bytes.len() {
        return Err(malformed());
    }
    if authority.encode_to_vec() != authority_bytes {
        return Err(malformed());
    }
    let measurement = match wire.u8()? {
        0 => None,
        1 => Some(ByteCharge {
            introduction_bytes: wire.u64()?,
            transfer_bytes: wire.u64()?,
            trace_bytes: wire.u64()?,
        }),
        _ => return Err(malformed()),
    };
    let legacy_amount = match wire.u8()? {
        0 => None,
        1 => Some(wire.u64()?),
        _ => return Err(malformed()),
    };
    // Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution; decision 6): the
    // mask of a COMM row in budget V5. A mask that is not canonical for the regions of the row
    // is malformed.
    let data_only = match (masked, kind) {
        (true, AuthorityByteEventKind::Comm) => {
            let mask = wire.bytes()?.to_vec();
            if !canonical_data_only(&mask, authority.regions.len()) {
                return Err(malformed());
            }
            mask
        }
        _ => Vec::new(),
    };
    Ok(Arc::new(ByteObservation {
        event_id,
        kind,
        authority,
        measurement,
        legacy_amount,
        // Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution).
        data_only,
    }))
}

/// Added by G3 (DR-135, S4): the decision byte of an attempt: 0 denied, 1
/// granted, 2 owner refused (R8). A granted attempt is never owner-refused.
fn decision_tag(attempt: &NativeBudgetAttempt) -> Result<u8, InterpreterError> {
    match (attempt.granted, attempt.owner_refused) {
        (false, false) => Ok(0),
        (true, false) => Ok(1),
        (false, true) => Ok(2),
        (true, true) => Err(malformed()),
    }
}

/// Added by G3 (DR-135, S4): the decision of a decision byte. Only version 3
/// knows the owner refusal.
fn decision(value: u8, version: WireVersion) -> Result<(bool, bool), InterpreterError> {
    match (value, version) {
        (0, _) => Ok((false, false)),
        (1, _) => Ok((true, false)),
        (2, WireVersion::V3) => Ok((false, true)),
        _ => Err(malformed()),
    }
}

/// Added by G3 (DR-135, S4): the maximum number of owner table entries. The
/// protected production limits keep no owner-table field, so the decoder
/// bounds the table by the authority-node limit of the budget trace. The
/// journal check bounds it by the room of the binding (the funding sources
/// minus the client payers).
fn owner_table_limit(limits: NativeRecordingWireLimits) -> usize { limits.budget.regions.regions }

// Changed by the ca-canary merge of 2026-11-28 (group C, option G; C1 owner-table switch;
// recording-format revision 2, "Owner table (G)"): each entry is its custody key (a 32-byte field),
// its budget (a 32-byte field) and its funded byte (u8 0 or 1), so it takes 40 + 40 + 1 = 81 bytes,
// and the custody keys are strictly ascending. It was:
// /// Added by G3 (DR-135, S4): writes the owner table (R3): each entry is the
// /// prost bytes of its canonical signature and its budget.
// ///
// /// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the budget is a U256 written as
// /// a 32-byte word (version 4). It was written with `wire.u64(entry.budget)`.
// fn write_owner_table(
//     wire: &mut Writer,
//     table: &[OwnerTableEntry],
//     limits: NativeRecordingWireLimits,
// ) -> Result<(), InterpreterError> {
//     if table.len() > owner_table_limit(limits) {
//         return Err(malformed());
//     }
//     wire.u64(length(table.len())?)?;
//     for entry in table {
//         canonical_cost_signature(&entry.signature).map_err(|_| malformed())?;
//         wire.bytes(&entry.signature.encode_to_vec())?;
//         wire.bytes(&entry.budget.to_be_bytes())?;
//     }
//     Ok(())
// }
fn write_owner_table(
    wire: &mut Writer,
    table: &[([u8; 32], OwnerTableEntry)],
    limits: NativeRecordingWireLimits,
) -> Result<(), InterpreterError> {
    if table.len() > owner_table_limit(limits)
        || table.windows(2).any(|pair| pair[0].0 >= pair[1].0)
    {
        return Err(malformed());
    }
    wire.u64(length(table.len())?)?;
    for (custody, entry) in table {
        wire.bytes(custody)?;
        wire.bytes(&entry.budget.to_be_bytes())?;
        wire.u8(u8::from(entry.funded))?;
    }
    Ok(())
}

// Changed by the ca-canary merge of 2026-11-28 (group C, option G; C1 owner-table switch;
// recording-format revision 2, "Owner table (G)"): each entry is a custody key, a budget and a
// funded byte. Custody keys that are not strictly ascending and a funded byte other than 0 or 1 are
// malformed. It was:
// /// Added by G3 (DR-135, S4): reads the owner table. Each signature must
// /// decode, encode to the same bytes, and be canonical.
// ///
// /// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the budget is a 32-byte word
// /// (version 4), read as a U256. It was read with `wire.u64()`.
// fn read_owner_table(
//     wire: &mut Reader<'_>,
//     limits: NativeRecordingWireLimits,
// ) -> Result<Arc<[OwnerTableEntry]>, InterpreterError> {
//     let count = bounded_count(wire.u64()?, owner_table_limit(limits))?;
//     let mut entries = Vec::with_capacity(count);
//     for _ in 0..count {
//         let bytes = wire.bytes()?;
//         let signature = CostSignature::decode(bytes).map_err(|_| malformed())?;
//         if signature.encoded_len() != bytes.len() || signature.encode_to_vec() != bytes {
//             return Err(malformed());
//         }
//         canonical_cost_signature(&signature).map_err(|_| malformed())?;
//         entries.push(OwnerTableEntry {
//             signature,
//             budget: U256::from_be_bytes(wire.fixed32()?),
//         });
//     }
//     Ok(entries.into())
// }
fn read_owner_table(
    wire: &mut Reader<'_>,
    limits: NativeRecordingWireLimits,
) -> Result<Arc<[([u8; 32], OwnerTableEntry)]>, InterpreterError> {
    let count = bounded_count(wire.u64()?, owner_table_limit(limits))?;
    let mut entries: Vec<([u8; 32], OwnerTableEntry)> = Vec::with_capacity(count);
    for _ in 0..count {
        let custody = wire.fixed32()?;
        let budget = U256::from_be_bytes(wire.fixed32()?);
        let funded = match wire.u8()? {
            0 => false,
            1 => true,
            _ => return Err(malformed()),
        };
        match entries.last() {
            Some((previous, _)) if *previous >= custody => return Err(malformed()),
            Some(_) | None => {}
        }
        entries.push((custody, OwnerTableEntry { budget, funded }));
    }
    Ok(entries.into())
}

/// Added by G3 (DR-135, S4 review): writes the restorations of an attempt
/// (R9): their count, then each introduction observation. Only a COMM
/// attempt restores data, and each restoration is a produce introduction.
/// `total` counts the restorations of the recording, which the attempt
/// limit bounds, because each restoration introduces at most one datum.
// Changed by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution; decision 6): the
// restorations take the version flag of their recording. The signature was:
// fn write_restorations(
//     wire: &mut Writer,
//     attempt: &NativeBudgetAttempt,
//     total: &mut usize,
//     limits: NativeRecordingWireLimits,
// ) -> Result<(), InterpreterError> {
fn write_restorations(
    wire: &mut Writer,
    attempt: &NativeBudgetAttempt,
    total: &mut usize,
    limits: NativeRecordingWireLimits,
    masked: bool,
) -> Result<(), InterpreterError> {
    if !attempt.restorations.is_empty() && attempt.occurrence.stage != NativeAttemptStage::Comm {
        return Err(malformed());
    }
    add_count(total, attempt.restorations.len(), limits.budget.attempts)?;
    wire.u64(length(attempt.restorations.len())?)?;
    for restoration in attempt.restorations.iter() {
        if restoration.kind != AuthorityByteEventKind::ProduceIntroduction {
            return Err(malformed());
        }
        // Changed by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution). It was:
        // write_observation(wire, restoration)?;
        write_observation(wire, restoration, masked)?;
    }
    Ok(())
}

/// Added by G3 (DR-135, S4 review): reads the restorations of an attempt of
/// `stage`, with the checks of `write_restorations`.
// Changed by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution; decision 6): the
// restorations take the version flag of their recording. The signature was:
// fn read_restorations(
//     wire: &mut Reader<'_>,
//     stage: NativeAttemptStage,
//     total: &mut usize,
//     limits: NativeRecordingWireLimits,
// ) -> Result<Arc<[Arc<ByteObservation>]>, InterpreterError> {
fn read_restorations(
    wire: &mut Reader<'_>,
    stage: NativeAttemptStage,
    total: &mut usize,
    limits: NativeRecordingWireLimits,
    masked: bool,
) -> Result<Arc<[Arc<ByteObservation>]>, InterpreterError> {
    let count = bounded_count(wire.u64()?, limits.budget.attempts.saturating_sub(*total))?;
    add_count(total, count, limits.budget.attempts)?;
    if count != 0 && stage != NativeAttemptStage::Comm {
        return Err(malformed());
    }
    let mut restorations = Vec::with_capacity(count);
    for _ in 0..count {
        // Changed by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution). It was:
        // let restoration = read_observation(wire)?;
        let restoration = read_observation(wire, masked)?;
        if restoration.kind != AuthorityByteEventKind::ProduceIntroduction {
            return Err(malformed());
        }
        restorations.push(restoration);
    }
    Ok(restorations.into())
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S2 (b)): whether the scope flag
/// `scope` of the attempt `index` names an earlier granted COMM attempt whose firing field is a
/// plan (budget V5).
fn scope_names_a_firing(attempts: &[NativeBudgetAttempt], index: usize, scope: usize) -> bool {
    match attempts.get(scope) {
        Some(opener) => {
            scope < index
                && opener.granted
                && opener.occurrence.stage == NativeAttemptStage::Comm
                && opener.firing.is_some()
        }
        None => false,
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S2 (b)): writes the scope flag of
/// the attempt `index`: u8 0 outside a scope, or u8 1 and the index of the firing's COMM attempt.
fn write_scope(
    wire: &mut Writer,
    attempts: &[NativeBudgetAttempt],
    index: usize,
    scope: Option<usize>,
) -> Result<(), InterpreterError> {
    match scope {
        None => wire.u8(0),
        Some(scope) if scope_names_a_firing(attempts, index, scope) => {
            wire.u8(1)?;
            wire.u64(length(scope)?)
        }
        Some(_) => Err(malformed()),
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S2 (b)): reads the scope flag of the
/// attempt that follows `attempts`, with the checks of `write_scope`.
fn read_scope(
    wire: &mut Reader<'_>,
    attempts: &[NativeBudgetAttempt],
) -> Result<Option<usize>, InterpreterError> {
    match wire.u8()? {
        0 => Ok(None),
        1 => {
            let scope = usize::try_from(wire.u64()?).map_err(|_| malformed())?;
            match scope_names_a_firing(attempts, attempts.len(), scope) {
                true => Ok(Some(scope)),
                false => Err(malformed()),
            }
        }
        _ => Err(malformed()),
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; point 5; L2): the largest holder
/// count of a firing field: each holder takes at least 34 bytes of the recording's field.
fn firing_holder_limit(limits: NativeRecordingWireLimits) -> usize { limits.wire.field_bytes / 34 }

/// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; point 5): writes the firing field of
/// a COMM attempt (rev1 :411-440): u8 0, or u8 1, the bound, the payer index and the holder count,
/// then each holder as the prost bytes of its canonical signature and its 32-byte price. Other
/// stages write nothing and carry no field.
fn write_firing(
    wire: &mut Writer,
    attempt: &NativeBudgetAttempt,
    limits: NativeRecordingWireLimits,
) -> Result<(), InterpreterError> {
    let firing = match (attempt.occurrence.stage, attempt.firing.as_ref()) {
        (NativeAttemptStage::Comm, None) => return wire.u8(0),
        (NativeAttemptStage::Comm, Some(firing)) => firing,
        (
            NativeAttemptStage::ProduceIntroduction | NativeAttemptStage::ConsumeIntroduction,
            None,
        ) => {
            return Ok(());
        }
        (NativeAttemptStage::ProduceIntroduction | NativeAttemptStage::ConsumeIntroduction, _) => {
            return Err(malformed());
        }
    };
    let count = firing.holders.len();
    if count == 0 || count > firing_holder_limit(limits) || firing.payer >= count {
        return Err(malformed());
    }
    wire.u8(1)?;
    wire.u64(firing.bound)?;
    wire.u64(length(firing.payer)?)?;
    wire.u64(length(count)?)?;
    for (signature, price) in firing.holders.iter() {
        canonical_cost_signature(signature).map_err(|_| malformed())?;
        wire.bytes(&signature.encode_to_vec())?;
        wire.u256(*price)?;
    }
    Ok(())
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; point 5): reads the firing field of
/// an attempt at `stage`, with the checks of `write_firing`: 1 <= m <= `field_bytes / 34` (L2),
/// payer < m, and each signature decodes, encodes to the same bytes and is canonical.
fn read_firing(
    wire: &mut Reader<'_>,
    stage: NativeAttemptStage,
    limits: NativeRecordingWireLimits,
) -> Result<Option<RecordedFiring>, InterpreterError> {
    match stage {
        NativeAttemptStage::Comm => {}
        NativeAttemptStage::ProduceIntroduction | NativeAttemptStage::ConsumeIntroduction => {
            return Ok(None);
        }
    }
    match wire.u8()? {
        0 => return Ok(None),
        1 => {}
        _ => return Err(malformed()),
    }
    let bound = wire.u64()?;
    let payer = usize::try_from(wire.u64()?).map_err(|_| malformed())?;
    let count = bounded_count(wire.u64()?, firing_holder_limit(limits))?;
    if count == 0 || payer >= count {
        return Err(malformed());
    }
    let mut holders = Vec::with_capacity(count);
    for _ in 0..count {
        let bytes = wire.bytes()?;
        let signature = CostSignature::decode(bytes).map_err(|_| malformed())?;
        if signature.encoded_len() != bytes.len() || signature.encode_to_vec() != bytes {
            return Err(malformed());
        }
        canonical_cost_signature(&signature).map_err(|_| malformed())?;
        holders.push((signature, wire.u256()?));
    }
    Ok(Some(RecordedFiring {
        bound,
        payer,
        holders: holders.into(),
    }))
}

pub fn encode_native_budget_recording(
    recording: &NativeBudgetRecording,
    limits: NativeRecordingWireLimits,
) -> Result<Vec<u8>, InterpreterError> {
    if recording
        .attempts
        .len()
        .checked_add(recording.retries.len())
        .filter(|n| *n <= limits.budget.attempts)
        .is_none()
    {
        return Err(malformed());
    }
    let mut wire = Writer {
        wire: PhloWireEncoder::new(limits.wire),
    };
    // Changed by G3 (DR-135, S4): version 3 (owner refusals and the owner
    // table).
    // wire.bytes(BUDGET_DOMAIN_V2)?;
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): version 4 (32-byte owner
    // budgets).
    // wire.bytes(BUDGET_DOMAIN_V3)?;
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): version 5 (the
    // refused event). It was:
    // wire.bytes(BUDGET_DOMAIN_V4)?;
    wire.bytes(BUDGET_DOMAIN_V5)?;
    wire.bytes(&recording.session)?;
    wire.u64(recording.used)?;
    wire.u64(length(recording.attempts.len())?)?;
    let paths = recording.paths.as_ref();
    let mut previous = PathId::ROOT;
    // Added by G3 (DR-135, S4 review): the restorations of the recording.
    let mut restorations = 0;
    // Changed by the ca-canary merge of 2026-11-25 (DR-140; step 6; S2 (b)): the scope flag names
    // an earlier attempt by its index. It was:
    // for attempt in recording.attempts.iter() {
    for (index, attempt) in recording.attempts.iter().enumerate() {
        write_occurrence_delta(
            &mut wire,
            paths,
            &attempt.occurrence,
            previous,
            limits.budget,
        )?;
        previous = attempt.occurrence.path;
        if attempt.occurrence.session != recording.session
            || NativeAttemptStage::from(attempt.observation.kind) != attempt.occurrence.stage
        {
            return Err(malformed());
        }
        // Changed by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution; decision 6):
        // budget V5 writes the data-only mask of a COMM row. It was:
        // write_observation(&mut wire, &attempt.observation)?;
        write_observation(&mut wire, &attempt.observation, true)?;
        // Changed by G3 (DR-135, S4): the decision byte of version 3.
        // wire.u8(u8::from(attempt.granted))?;
        wire.u8(decision_tag(attempt)?)?;
        // Added by G3 (DR-135, S4 review): the restorations of a peek COMM.
        // Changed by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution). It was:
        // write_restorations(&mut wire, attempt, &mut restorations, limits)?;
        write_restorations(&mut wire, attempt, &mut restorations, limits, true)?;
        // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S2 (b), point 5): the scope
        // flag of every attempt and the firing field of a COMM attempt (budget V5).
        write_scope(&mut wire, &recording.attempts, index, attempt.scope)?;
        write_firing(&mut wire, attempt, limits)?;
    }
    wire.u64(length(recording.retries.len())?)?;
    for retry in recording.retries.iter() {
        write_occurrence_delta(&mut wire, paths, &retry.occurrence, previous, limits.budget)?;
        previous = retry.occurrence.path;
        if retry.occurrence.session != recording.session
            || NativeAttemptStage::from(retry.observation.kind) != retry.occurrence.stage
        {
            return Err(malformed());
        }
        // Changed by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution; decision 6).
        // It was:
        // write_observation(&mut wire, &retry.observation)?;
        write_observation(&mut wire, &retry.observation, true)?;
        wire.u64(length(retry.accepted_attempt)?)?;
        wire.u64(length(retry.fresh_before)?)?;
    }
    // Added by G3 (DR-135, S4): the owner table (R3).
    write_owner_table(&mut wire, &recording.owner_table, limits)?;
    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a).
    write_limit(&mut wire, recording.limit)?;
    Ok(wire.finish())
}

pub fn decode_native_budget_recording(
    input: &[u8],
    limits: NativeRecordingWireLimits,
) -> Result<NativeBudgetRecording, InterpreterError> {
    let mut wire = Reader::new(input, limits.wire)?;
    // Changed by G3 (DR-135, S4): version 3 adds owner refusals and the owner
    // table. Versions 1 and 2 still decode.
    // let delta = match wire.bytes()? {
    //     BUDGET_DOMAIN => false,
    //     BUDGET_DOMAIN_V2 => true,
    //     _ => return Err(malformed()),
    // };
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): only version 4 decodes (D5).
    // Version 4 has the layout of version 3 with 32-byte owner budgets, so it is read with the
    // version 3 layout, and `read_owner_table` reads the 32-byte budgets. The match was:
    // let version = match wire.bytes()? {
    //     BUDGET_DOMAIN => WireVersion::V1,
    //     BUDGET_DOMAIN_V2 => WireVersion::V2,
    //     BUDGET_DOMAIN_V3 => WireVersion::V3,
    //     _ => return Err(malformed()),
    // };
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): version 5 adds
    // the refused event after the owner table; version 4 decodes with none. It was:
    // let version = match wire.bytes()? {
    //     BUDGET_DOMAIN_V4 => WireVersion::V3,
    //     _ => return Err(malformed()),
    // };
    let (version, limited) = match wire.bytes()? {
        BUDGET_DOMAIN_V4 => (WireVersion::V3, false),
        BUDGET_DOMAIN_V5 => (WireVersion::V3, true),
        _ => return Err(malformed()),
    };
    let delta = version.delta();
    let session = wire.fixed32()?;
    let used = wire.u64()?;
    let attempts_count = bounded_count(wire.u64()?, limits.budget.attempts)?;
    let mut paths = NativePathTrie::new(limits.budget.path_segments);
    let mut attempts = Vec::<NativeBudgetAttempt>::with_capacity(attempts_count);
    // Added by G3 (DR-135, S4 review): the restorations of the recording.
    let mut restorations_total = 0;
    for _ in 0..attempts_count {
        let previous = attempts
            .last()
            .map_or(PathId::ROOT, |attempt| attempt.occurrence.path);
        let occurrence = if delta {
            read_occurrence_delta(&mut wire, &mut paths, previous, limits)?
        } else {
            read_occurrence(&mut wire, &mut paths, limits)?
        };
        // Changed by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution; decision 6):
        // budget V5 reads the mask of a COMM row, and version 4 decodes with an empty mask. It
        // was:
        // let observation = read_observation(&mut wire)?;
        let observation = read_observation(&mut wire, limited)?;
        // Changed by G3 (DR-135, S4): the decision byte of version 3.
        // let granted = match wire.u8()? {
        //     0 => false,
        //     1 => true,
        //     _ => return Err(malformed()),
        // };
        let (granted, owner_refused) = decision(wire.u8()?, version)?;
        if occurrence.session != session || occurrence.stage != observation.kind.into() {
            return Err(malformed());
        }
        // Changed by G3 (DR-135, S4): the attempt records its owner decision.
        // attempts.push(NativeBudgetAttempt {
        //     occurrence,
        //     observation,
        //     granted,
        // });
        // Added by G3 (DR-135, S4 review): the restorations of version 3.
        let restorations = match version {
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5; recording
            // format F6): the match names the journal version 4, which no budget recording has.
            // It was:
            // WireVersion::V3 => {
            // Changed by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution; decision
            // 6): the restorations take the version flag. It was:
            // WireVersion::V3 | WireVersion::V4 => {
            //     read_restorations(&mut wire, occurrence.stage, &mut restorations_total, limits)?
            // }
            WireVersion::V3 | WireVersion::V4 => read_restorations(
                &mut wire,
                occurrence.stage,
                &mut restorations_total,
                limits,
                limited,
            )?,
            WireVersion::V1 | WireVersion::V2 => Arc::from([]),
        };
        // Changed by G3 (DR-135, S4 review): the attempt keeps its
        // restorations.
        // attempts.push(NativeBudgetAttempt {
        //     occurrence,
        //     observation,
        //     granted,
        //     owner_refused,
        // });
        // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S2 (b), point 5): the scope
        // flag and the firing field of budget V5.
        let (scope, firing) = match limited {
            true => (
                read_scope(&mut wire, &attempts)?,
                read_firing(&mut wire, occurrence.stage, limits)?,
            ),
            false => (None, None),
        };
        attempts.push(NativeBudgetAttempt {
            occurrence,
            observation,
            granted,
            owner_refused,
            restorations,
            // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S2 (b), point 5).
            scope,
            firing,
        });
    }
    let retries_count = bounded_count(wire.u64()?, limits.budget.attempts - attempts_count)?;
    let mut retries = Vec::<NativeBudgetRetry>::with_capacity(retries_count);
    for _ in 0..retries_count {
        let previous = retries
            .last()
            .map(|retry| retry.occurrence.path)
            .or_else(|| attempts.last().map(|attempt| attempt.occurrence.path))
            .unwrap_or(PathId::ROOT);
        let occurrence = if delta {
            read_occurrence_delta(&mut wire, &mut paths, previous, limits)?
        } else {
            read_occurrence(&mut wire, &mut paths, limits)?
        };
        // Changed by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution; decision 6).
        // It was:
        // let observation = read_observation(&mut wire)?;
        let observation = read_observation(&mut wire, limited)?;
        let accepted_attempt = bounded_count(wire.u64()?, attempts_count.saturating_sub(1))?;
        let fresh_before = bounded_count(wire.u64()?, attempts_count)?;
        if occurrence.session != session
            || occurrence.stage != observation.kind.into()
            || accepted_attempt >= fresh_before
        {
            return Err(malformed());
        }
        retries.push(NativeBudgetRetry {
            occurrence,
            observation,
            accepted_attempt,
            fresh_before,
        });
    }
    // Added by G3 (DR-135, S4): the owner table of version 3 (R3).
    // Changed by the ca-canary merge of 2026-11-28 (group C, option G; C1 owner-table switch;
    // recording-format revision 2, "Owner table (G)"): version 5 reads the table of custody keys,
    // budgets and funded bytes. A version 4 entry carries a signature and no custody key, so a
    // version 4 recording decodes only with an empty table, whose count encodes the same in both
    // layouts. It was:
    // let owner_table = match version {
    //     // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5; recording format
    //     // F6): the match names the journal version 4, which no budget recording has. It was:
    //     // WireVersion::V3 => read_owner_table(&mut wire, limits)?,
    //     WireVersion::V3 | WireVersion::V4 => read_owner_table(&mut wire, limits)?,
    //     WireVersion::V1 | WireVersion::V2 => Arc::from([]),
    // };
    let owner_table = match (version, limited) {
        (WireVersion::V3 | WireVersion::V4, true) => read_owner_table(&mut wire, limits)?,
        (WireVersion::V3 | WireVersion::V4, false) => match wire.u64()? {
            0 => Arc::from([]),
            _ => return Err(malformed()),
        },
        (WireVersion::V1 | WireVersion::V2, _) => Arc::from([]),
    };
    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a).
    let limit = match limited {
        true => read_limit(&mut wire, limits)?,
        false => None,
    };
    wire.finish()?;
    Ok(NativeBudgetRecording {
        session,
        attempts: attempts.into(),
        retries: retries.into(),
        used,
        paths: Arc::new(paths),
        // Added by G3 (DR-135, S4).
        owner_table,
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a).
        limit,
        budget_v5: limited,
    })
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the bytes of the
/// version 5 recording outside its attempts and retries (domain, session, used, both counts and the
/// largest refused event) with the owner table `table`, and the bytes of the journal outside its
/// rows (domain and count).
pub(super) fn evidence_header_bytes<'a>(
    table: impl Iterator<Item = &'a OwnerTableEntry>,
) -> (u64, u64) {
    let field = |payload: usize| 8_u64.saturating_add(u64::try_from(payload).unwrap_or(u64::MAX));
    // Changed by the ca-canary merge of 2026-11-28 (group C, option G; C1 owner-table switch;
    // recording-format revision 2, "Owner table (G)"): an entry is a custody field, a budget field
    // and a funded byte. It was:
    // let entries = table.fold(8_u64, |total, entry| {
    //     total
    //         .saturating_add(field(entry.signature.encoded_len()))
    //         .saturating_add(field(32))
    // });
    let entries = table.fold(8_u64, |total, _| {
        total
            .saturating_add(field(32))
            .saturating_add(field(32))
            .saturating_add(1)
    });
    let recording = field(BUDGET_DOMAIN_V5.len())
        .saturating_add(field(32))
        .saturating_add(24)
        .saturating_add(2 + field(32))
        .saturating_add(entries);
    (recording, field(JOURNAL_DOMAIN_V4.len()).saturating_add(8))
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): writes the refused
/// event of version 5.
fn write_limit(wire: &mut Writer, limit: Option<RefusedEvent>) -> Result<(), InterpreterError> {
    let Some(event) = limit else {
        return wire.u8(0);
    };
    wire.u8(1)?;
    match event {
        RefusedEvent::Start { source } => {
            wire.u8(0)?;
            wire.bytes(&source)
        }
        RefusedEvent::Attempt { row, stage } => {
            wire.u8(1)?;
            wire.u64(length(row)?)?;
            wire.u8(stage_tag(stage))
        }
        RefusedEvent::Refusal { row } => {
            wire.u8(2)?;
            wire.u64(length(row)?)
        }
        RefusedEvent::CommSource { row } => {
            wire.u8(3)?;
            wire.u64(length(row)?)
        }
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): reads the refused
/// event of version 5. A row is below the operation limit; the tags 4 and 5 and every other tag
/// are malformed.
fn read_limit(
    wire: &mut Reader<'_>,
    limits: NativeRecordingWireLimits,
) -> Result<Option<RefusedEvent>, InterpreterError> {
    match wire.u8()? {
        0 => return Ok(None),
        1 => {}
        _ => return Err(malformed()),
    }
    let row_limit = limits.operations.saturating_sub(1);
    let event = match wire.u8()? {
        0 => RefusedEvent::Start {
            source: wire.fixed32()?,
        },
        1 => RefusedEvent::Attempt {
            row: bounded_count(wire.u64()?, row_limit)?,
            stage: stage(wire.u8()?)?,
        },
        2 => RefusedEvent::Refusal {
            row: bounded_count(wire.u64()?, row_limit)?,
        },
        3 => RefusedEvent::CommSource {
            row: bounded_count(wire.u64()?, row_limit)?,
        },
        _ => return Err(malformed()),
    };
    Ok(Some(event))
}

fn add_count(total: &mut usize, extra: usize, limit: usize) -> Result<(), InterpreterError> {
    *total = total
        .checked_add(extra)
        .filter(|next| *next <= limit)
        .ok_or_else(malformed)?;
    Ok(())
}

fn write_produce(wire: &mut Writer, source: &NativeProduceSource) -> Result<(), InterpreterError> {
    wire.bytes(&source.channel)?;
    wire.bytes(&source.hash)?;
    wire.u8(u8::from(source.persistent))
}

fn read_produce(wire: &mut Reader<'_>) -> Result<NativeProduceSource, InterpreterError> {
    let channel = wire.fixed32()?;
    let hash = wire.fixed32()?;
    let persistent = match wire.u8()? {
        0 => false,
        1 => true,
        _ => return Err(malformed()),
    };
    Ok(NativeProduceSource {
        channel,
        hash,
        persistent,
    })
}

fn write_consume(
    wire: &mut Writer,
    source: &NativeConsumeSource,
    sources: &mut usize,
    limits: NativeRecordingWireLimits,
) -> Result<(), InterpreterError> {
    add_count(sources, source.channels.len(), limits.source_entries)?;
    wire.u64(length(source.channels.len())?)?;
    for channel in source.channels.iter() {
        wire.bytes(channel)?;
    }
    wire.bytes(&source.hash)?;
    wire.u8(u8::from(source.persistent))
}

fn read_consume(
    wire: &mut Reader<'_>,
    sources: &mut usize,
    limits: NativeRecordingWireLimits,
) -> Result<NativeConsumeSource, InterpreterError> {
    let count = bounded_count(wire.u64()?, limits.source_entries.saturating_sub(*sources))?;
    add_count(sources, count, limits.source_entries)?;
    let mut channels = Vec::with_capacity(count);
    for _ in 0..count {
        channels.push(wire.fixed32()?);
    }
    let hash = wire.fixed32()?;
    let persistent = match wire.u8()? {
        0 => false,
        1 => true,
        _ => return Err(malformed()),
    };
    Ok(NativeConsumeSource {
        channels: channels.into(),
        hash,
        persistent,
    })
}

fn write_link(wire: &mut Writer, link: NativeObservationLink) -> Result<(), InterpreterError> {
    match link {
        NativeObservationLink::Attempt(index) => {
            wire.u8(0)?;
            wire.u64(length(index)?)
        }
        NativeObservationLink::Retry(index) => {
            wire.u8(1)?;
            wire.u64(length(index)?)
        }
        // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S4): introduction tag 3, then
        // the index of the deferral row (a u64, as the other indices of this wire).
        NativeObservationLink::Precharged(row) => {
            wire.u8(3)?;
            wire.u64(length(row)?)
        }
    }
}

fn read_link(
    wire: &mut Reader<'_>,
    limits: NativeBudgetTraceLimits,
) -> Result<NativeObservationLink, InterpreterError> {
    let tag = wire.u8()?;
    let index = bounded_count(wire.u64()?, limits.attempts)?;
    match tag {
        0 => Ok(NativeObservationLink::Attempt(index)),
        1 => Ok(NativeObservationLink::Retry(index)),
        _ => Err(malformed()),
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording format F7):
/// reads an introduction: tags 0 and 1 as `read_link`, and in version 4 tag 2, an absent
/// introduction with no index. The tag is read first.
// Changed by the ca-canary merge of 2026-11-25 (DR-140; step 6; S4): the reader takes the index of
// the row, which bounds the deferral row of tag 3. It was:
// fn read_introduction(
//     wire: &mut Reader<'_>,
//     limits: NativeBudgetTraceLimits,
//     version: WireVersion,
// ) -> Result<Option<NativeObservationLink>, InterpreterError> {
fn read_introduction(
    wire: &mut Reader<'_>,
    limits: NativeBudgetTraceLimits,
    version: WireVersion,
    row: usize,
) -> Result<Option<NativeObservationLink>, InterpreterError> {
    match (wire.u8()?, version) {
        (0, _) => Ok(Some(NativeObservationLink::Attempt(bounded_count(
            wire.u64()?,
            limits.attempts,
        )?))),
        (1, _) => Ok(Some(NativeObservationLink::Retry(bounded_count(
            wire.u64()?,
            limits.attempts,
        )?))),
        (2, WireVersion::V4) => Ok(None),
        // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S4): in version 4, tag 3 names
        // an earlier row, the deferral row of a run.
        (3, WireVersion::V4) => {
            let deferral = usize::try_from(wire.u64()?).map_err(|_| malformed())?;
            match deferral < row {
                true => Ok(Some(NativeObservationLink::Precharged(deferral))),
                false => Err(malformed()),
            }
        }
        _ => Err(malformed()),
    }
}

fn write_i32(wire: &mut Writer, value: i32) -> Result<(), InterpreterError> {
    wire.u64(u64::from(value as u32))
}

fn read_i32(wire: &mut Reader<'_>) -> Result<i32, InterpreterError> {
    let value = u32::try_from(wire.u64()?).map_err(|_| malformed())?;
    Ok(value as i32)
}

// Changed by G3 (DR-135, S4): the COMM source codec moved into
// `write_comm_source` and `read_comm_source`, which the refused COMMs share
// without a link (R7). The bytes of a COMM do not change.
// fn write_comm(
//     wire: &mut Writer,
//     comm: &NativeCommRecord,
//     sources: &mut usize,
//     limits: NativeRecordingWireLimits,
// ) -> Result<(), InterpreterError> {
//     add_count(sources, 1, limits.source_entries)?;
//     write_consume(wire, &comm.source.consume, sources, limits)?;
//     add_count(sources, comm.source.produces.len(), limits.source_entries)?;
//     wire.u64(length(comm.source.produces.len())?)?;
//     for source in comm.source.produces.iter() {
//         write_produce(wire, source)?;
//     }
//     add_count(sources, comm.source.peeks.len(), limits.source_entries)?;
//     wire.u64(length(comm.source.peeks.len())?)?;
//     for &index in comm.source.peeks.iter() {
//         write_i32(wire, index)?;
//     }
//     add_count(
//         sources,
//         comm.source.repetitions.len(),
//         limits.source_entries,
//     )?;
//     wire.u64(length(comm.source.repetitions.len())?)?;
//     for (source, count) in comm.source.repetitions.iter() {
//         write_produce(wire, source)?;
//         write_i32(wire, *count)?;
//     }
//     write_link(wire, comm.observation)
// }
//
// fn read_comm(
//     wire: &mut Reader<'_>,
//     sources: &mut usize,
//     limits: NativeRecordingWireLimits,
// ) -> Result<NativeCommRecord, InterpreterError> {
//     add_count(sources, 1, limits.source_entries)?;
//     let consume = read_consume(wire, sources, limits)?;
//     let count = bounded_count(wire.u64()?, limits.source_entries.saturating_sub(*sources))?;
//     add_count(sources, count, limits.source_entries)?;
//     let mut produces = Vec::with_capacity(count);
//     for _ in 0..count {
//         produces.push(read_produce(wire)?);
//     }
//     let count = bounded_count(wire.u64()?, limits.source_entries.saturating_sub(*sources))?;
//     add_count(sources, count, limits.source_entries)?;
//     let mut peeks = Vec::with_capacity(count);
//     for _ in 0..count {
//         peeks.push(read_i32(wire)?);
//     }
//     let count = bounded_count(wire.u64()?, limits.source_entries.saturating_sub(*sources))?;
//     add_count(sources, count, limits.source_entries)?;
//     let mut repetitions = Vec::with_capacity(count);
//     for _ in 0..count {
//         repetitions.push((read_produce(wire)?, read_i32(wire)?));
//     }
//     let observation = read_link(wire, limits.budget)?;
//     Ok(NativeCommRecord {
//         source: Arc::new(NativeCommSource {
//             consume,
//             produces: produces.into(),
//             peeks: peeks.into(),
//             repetitions: repetitions.into(),
//         }),
//         observation,
//     })
// }
fn write_comm(
    wire: &mut Writer,
    comm: &NativeCommRecord,
    sources: &mut usize,
    limits: NativeRecordingWireLimits,
) -> Result<(), InterpreterError> {
    write_comm_source(wire, &comm.source, sources, limits)?;
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): COMM tag 1 has
    // a link; a source-only COMM is written by its caller. It was:
    // write_link(wire, comm.observation)
    match comm.observation {
        Some(link) => write_link(wire, link),
        None => Err(malformed()),
    }
}

fn write_comm_source(
    wire: &mut Writer,
    source: &NativeCommSource,
    sources: &mut usize,
    limits: NativeRecordingWireLimits,
) -> Result<(), InterpreterError> {
    add_count(sources, 1, limits.source_entries)?;
    write_consume(wire, &source.consume, sources, limits)?;
    add_count(sources, source.produces.len(), limits.source_entries)?;
    wire.u64(length(source.produces.len())?)?;
    for produce in source.produces.iter() {
        write_produce(wire, produce)?;
    }
    add_count(sources, source.peeks.len(), limits.source_entries)?;
    wire.u64(length(source.peeks.len())?)?;
    for &index in source.peeks.iter() {
        write_i32(wire, index)?;
    }
    add_count(sources, source.repetitions.len(), limits.source_entries)?;
    wire.u64(length(source.repetitions.len())?)?;
    for (produce, count) in source.repetitions.iter() {
        write_produce(wire, produce)?;
        write_i32(wire, *count)?;
    }
    Ok(())
}

fn read_comm(
    wire: &mut Reader<'_>,
    sources: &mut usize,
    limits: NativeRecordingWireLimits,
) -> Result<NativeCommRecord, InterpreterError> {
    let source = read_comm_source(wire, sources, limits)?;
    let observation = read_link(wire, limits.budget)?;
    Ok(NativeCommRecord {
        source: Arc::new(source),
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a). It was:
        // observation,
        observation: Some(observation),
    })
}

fn read_comm_source(
    wire: &mut Reader<'_>,
    sources: &mut usize,
    limits: NativeRecordingWireLimits,
) -> Result<NativeCommSource, InterpreterError> {
    add_count(sources, 1, limits.source_entries)?;
    let consume = read_consume(wire, sources, limits)?;
    let count = bounded_count(wire.u64()?, limits.source_entries.saturating_sub(*sources))?;
    add_count(sources, count, limits.source_entries)?;
    let mut produces = Vec::with_capacity(count);
    for _ in 0..count {
        produces.push(read_produce(wire)?);
    }
    let count = bounded_count(wire.u64()?, limits.source_entries.saturating_sub(*sources))?;
    add_count(sources, count, limits.source_entries)?;
    let mut peeks = Vec::with_capacity(count);
    for _ in 0..count {
        peeks.push(read_i32(wire)?);
    }
    let count = bounded_count(wire.u64()?, limits.source_entries.saturating_sub(*sources))?;
    add_count(sources, count, limits.source_entries)?;
    let mut repetitions = Vec::with_capacity(count);
    for _ in 0..count {
        repetitions.push((read_produce(wire)?, read_i32(wire)?));
    }
    Ok(NativeCommSource {
        consume,
        produces: produces.into(),
        peeks: peeks.into(),
        repetitions: repetitions.into(),
    })
}

/// Added by G3 (DR-135, S4): writes the refused COMMs of a row: each COMM
/// source without its link, then its position (R7). Their sources count
/// toward the source entries.
fn write_refusals(
    wire: &mut Writer,
    refusals: &[NativeRefusal],
    sources: &mut usize,
    limits: NativeRecordingWireLimits,
) -> Result<(), InterpreterError> {
    wire.u64(length(refusals.len())?)?;
    for refusal in refusals {
        write_comm_source(wire, &refusal.source, sources, limits)?;
        wire.u64(length(refusal.position)?)?;
    }
    Ok(())
}

/// Added by G3 (DR-135, S4): reads the refused COMMs of a row. Each refusal
/// takes at least one source entry, so the remaining entries bound the
/// count.
fn read_refusals(
    wire: &mut Reader<'_>,
    sources: &mut usize,
    limits: NativeRecordingWireLimits,
) -> Result<Arc<[NativeRefusal]>, InterpreterError> {
    let count = bounded_count(wire.u64()?, limits.source_entries.saturating_sub(*sources))?;
    let mut refusals = Vec::with_capacity(count);
    for _ in 0..count {
        let source = Arc::new(read_comm_source(wire, sources, limits)?);
        let position = bounded_count(wire.u64()?, limits.budget.attempts)?;
        refusals.push(NativeRefusal { source, position });
    }
    Ok(refusals.into())
}

fn completion_tag(completion: RSpaceOperationCompletion) -> u8 {
    match completion {
        RSpaceOperationCompletion::Stored => 0,
        RSpaceOperationCompletion::Matched => 1,
        RSpaceOperationCompletion::Rejected => 2,
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5; recording format
        // F6).
        RSpaceOperationCompletion::NativeStored => 3,
        // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S3): the encoder writes the
        // firing after the tag.
        RSpaceOperationCompletion::Deferred { .. } => 4,
    }
}

fn completion(value: u8) -> Result<RSpaceOperationCompletion, InterpreterError> {
    match value {
        0 => Ok(RSpaceOperationCompletion::Stored),
        1 => Ok(RSpaceOperationCompletion::Matched),
        2 => Ok(RSpaceOperationCompletion::Rejected),
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5; recording format
        // F6): the journal decoder accepts this tag only under the rule of version 4.
        3 => Ok(RSpaceOperationCompletion::NativeStored),
        _ => Err(malformed()),
    }
}

/// Encodes the journal rows. Their path ids name nodes of `paths`, the path
/// trie of the recording that the journal belongs to (C7b, DR-86).
pub fn encode_native_operation_journal(
    operations: &[NativeOperationRecord],
    paths: &NativePathTrie,
    limits: NativeRecordingWireLimits,
) -> Result<Vec<u8>, InterpreterError> {
    if operations.len() > limits.operations {
        return Err(malformed());
    }
    let mut wire = Writer {
        wire: PhloWireEncoder::new(limits.wire),
    };
    // Changed by G3 (DR-135, S4): version 3 (refused COMMs).
    // wire.bytes(JOURNAL_DOMAIN_V2)?;
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5; recording format F6):
    // version 4 (native-store rows). It was:
    // wire.bytes(JOURNAL_DOMAIN_V3)?;
    wire.bytes(JOURNAL_DOMAIN_V4)?;
    wire.u64(length(operations.len())?)?;
    let (mut sources, mut footprints, mut footprint_bytes, mut edges) = (0, 0, 0, 0);
    let mut previous = PathId::ROOT;
    for row in operations {
        wire.bytes(&row.occurrence.session)?;
        write_path_delta(
            &mut wire,
            paths,
            row.occurrence.path,
            previous,
            limits.budget.path_segments,
        )?;
        previous = row.occurrence.path;
        add_count(&mut sources, 1, limits.source_entries)?;
        match &row.source {
            NativeOperationSource::Produce(source) => {
                wire.u8(0)?;
                write_produce(&mut wire, source)?;
            }
            NativeOperationSource::Consume(source) => {
                wire.u8(1)?;
                write_consume(&mut wire, source, &mut sources, limits)?;
            }
        }
        match &row.consume_peeks {
            None => wire.u8(0)?,
            Some(peeks) => {
                wire.u8(1)?;
                add_count(&mut sources, peeks.len(), limits.source_entries)?;
                wire.u64(length(peeks.len())?)?;
                for &index in peeks.iter() {
                    write_i32(&mut wire, index)?;
                }
            }
        }
        add_count(
            &mut footprints,
            row.footprint.len(),
            limits.footprint_entries,
        )?;
        wire.u64(length(row.footprint.len())?)?;
        for channel in row.footprint.iter() {
            add_count(&mut footprint_bytes, channel.len(), limits.footprint_bytes)?;
            wire.bytes(channel)?;
        }
        add_count(&mut edges, row.predecessors.len(), limits.predecessor_edges)?;
        wire.u64(length(row.predecessors.len())?)?;
        for &index in row.predecessors.iter() {
            wire.u64(length(index)?)?;
        }
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording
        // format F7): an absent introduction is tag 2, and a source-only COMM is COMM tag 2. It
        // was:
        // write_link(&mut wire, row.introduction)?;
        // match &row.comm {
        //     None => wire.u8(0)?,
        //     Some(comm) => {
        //         wire.u8(1)?;
        //         write_comm(&mut wire, comm, &mut sources, limits)?;
        //     }
        // }
        match row.introduction {
            Some(link) => write_link(&mut wire, link)?,
            None => wire.u8(2)?,
        }
        match &row.comm {
            None => wire.u8(0)?,
            Some(comm) => match comm.observation {
                Some(_) => {
                    wire.u8(1)?;
                    write_comm(&mut wire, comm, &mut sources, limits)?;
                }
                None => {
                    wire.u8(2)?;
                    write_comm_source(&mut wire, &comm.source, &mut sources, limits)?;
                }
            },
        }
        // Added by G3 (DR-135, S4): the refused COMMs of the row (R7).
        write_refusals(&mut wire, &row.refusals, &mut sources, limits)?;
        wire.u8(completion_tag(row.completion))?;
        // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S3): the firing of completion 4.
        if let RSpaceOperationCompletion::Deferred { firing } = row.completion {
            wire.u64(length(firing)?)?;
        }
        wire.u64(length(row.budget_start)?)?;
        wire.u64(length(row.budget_end)?)?;
    }
    Ok(wire.finish())
}

/// Decodes the journal rows into the path trie of `recording`, which must not
/// be shared. The Σ s_i limit counts the recording and the journal together
/// (C7b, DR-86).
pub fn decode_native_operation_journal(
    input: &[u8],
    recording: &mut NativeBudgetRecording,
    limits: NativeRecordingWireLimits,
) -> Result<Arc<[NativeOperationRecord]>, InterpreterError> {
    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): truncated rows
    // pair with the refused event of the recording.
    let limited = recording.limit.is_some();
    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording format F7,
    // version pairing).
    let budget_v5 = recording.budget_v5;
    // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S3): bounds the firing of
    // completion 4.
    let attempts = recording.attempts.len();
    let paths = Arc::get_mut(&mut recording.paths).ok_or_else(|| {
        recording_error("native operation journal needs the recording's unshared path trie")
    })?;
    let mut wire = Reader::new(input, limits.wire)?;
    // Changed by G3 (DR-135, S4): version 3 adds the refused COMMs. Versions
    // 1 and 2 still decode, with no refusals.
    // let delta = match wire.bytes()? {
    //     JOURNAL_DOMAIN => false,
    //     JOURNAL_DOMAIN_V2 => true,
    //     _ => return Err(malformed()),
    // };
    let version = match wire.bytes()? {
        JOURNAL_DOMAIN => WireVersion::V1,
        JOURNAL_DOMAIN_V2 => WireVersion::V2,
        JOURNAL_DOMAIN_V3 => WireVersion::V3,
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5; recording format
        // F6).
        JOURNAL_DOMAIN_V4 => WireVersion::V4,
        _ => return Err(malformed()),
    };
    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording format F7,
    // version pairing): a version 5 recording pairs only with a version 4 journal.
    if budget_v5 && !matches!(version, WireVersion::V4) {
        return Err(malformed());
    }
    let delta = version.delta();
    let count = bounded_count(wire.u64()?, limits.operations)?;
    let mut operations = Vec::<NativeOperationRecord>::with_capacity(count);
    let (mut sources, mut footprints, mut footprint_bytes, mut edges) = (0, 0, 0, 0);
    for _ in 0..count {
        let previous = operations
            .last()
            .map_or(PathId::ROOT, |row| row.occurrence.path);
        let occurrence = NativeOperationOccurrence {
            session: wire.fixed32()?,
            path: if delta {
                read_path_delta(
                    &mut wire,
                    paths,
                    previous,
                    limits.budget.path_segments,
                    limits.total_path_segments,
                )?
            } else {
                read_path(
                    &mut wire,
                    paths,
                    limits.budget.path_segments,
                    limits.total_path_segments,
                )?
            },
        };
        add_count(&mut sources, 1, limits.source_entries)?;
        let source = match wire.u8()? {
            0 => NativeOperationSource::Produce(read_produce(&mut wire)?),
            1 => NativeOperationSource::Consume(read_consume(&mut wire, &mut sources, limits)?),
            _ => return Err(malformed()),
        };
        let consume_peeks = match wire.u8()? {
            0 => None,
            1 => {
                let count =
                    bounded_count(wire.u64()?, limits.source_entries.saturating_sub(sources))?;
                add_count(&mut sources, count, limits.source_entries)?;
                let mut peeks = Vec::with_capacity(count);
                for _ in 0..count {
                    peeks.push(read_i32(&mut wire)?);
                }
                Some(Arc::from(peeks))
            }
            _ => return Err(malformed()),
        };
        let count = bounded_count(
            wire.u64()?,
            limits.footprint_entries.saturating_sub(footprints),
        )?;
        add_count(&mut footprints, count, limits.footprint_entries)?;
        let mut footprint = Vec::with_capacity(count);
        for _ in 0..count {
            let bytes = wire.bytes()?;
            add_count(&mut footprint_bytes, bytes.len(), limits.footprint_bytes)?;
            footprint.push(Arc::from(bytes));
        }
        let count = bounded_count(wire.u64()?, limits.predecessor_edges.saturating_sub(edges))?;
        add_count(&mut edges, count, limits.predecessor_edges)?;
        let mut predecessors = Vec::with_capacity(count);
        for _ in 0..count {
            predecessors.push(bounded_count(wire.u64()?, limits.operations)?);
        }
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording
        // format F7): version 4 has the absent introduction (tag 2) and the source-only COMM (COMM
        // tag 2). It was:
        // let introduction = read_link(&mut wire, limits.budget)?;
        // let comm = match wire.u8()? {
        //     0 => None,
        //     1 => Some(read_comm(&mut wire, &mut sources, limits)?),
        //     _ => return Err(malformed()),
        // };
        // Changed by the ca-canary merge of 2026-11-25 (DR-140; step 6; S4): tag 3 is bounded by
        // the row index. It was:
        // let introduction = read_introduction(&mut wire, limits.budget, version)?;
        let introduction = read_introduction(&mut wire, limits.budget, version, operations.len())?;
        let comm = match (wire.u8()?, version) {
            (0, _) => None,
            (1, _) => Some(read_comm(&mut wire, &mut sources, limits)?),
            (2, WireVersion::V4) => Some(NativeCommRecord {
                source: Arc::new(read_comm_source(&mut wire, &mut sources, limits)?),
                observation: None,
            }),
            _ => return Err(malformed()),
        };
        // Added by G3 (DR-135, S4): the refused COMMs of version 3 (R7).
        let refusals = match version {
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5; recording
            // format F6): version 4 also has the refused COMMs. It was:
            // WireVersion::V3 => read_refusals(&mut wire, &mut sources, limits)?,
            WireVersion::V3 | WireVersion::V4 => read_refusals(&mut wire, &mut sources, limits)?,
            WireVersion::V1 | WireVersion::V2 => Arc::from([]),
        };
        // Changed by the ca-canary merge of 2026-11-25 (DR-140; step 6; S3): completion 4 is
        // followed by its firing, the index of a COMM attempt. It was:
        // let completion = completion(wire.u8()?)?;
        let completion = match wire.u8()? {
            4 => RSpaceOperationCompletion::Deferred {
                firing: usize::try_from(wire.u64()?).map_err(|_| malformed())?,
            },
            tag => completion(tag)?,
        };
        // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S3, S4): a deferral row has an
        // Attempt or Retry introduction, no COMM, no refusals, no footprint, no predecessors and a
        // firing below the attempt count. A run row names an earlier row and does not complete
        // `Deferred`. Both need a budget V5 recording.
        let precharged = matches!(introduction, Some(NativeObservationLink::Precharged(_)));
        if let RSpaceOperationCompletion::Deferred { firing } = completion {
            if !budget_v5
                || precharged
                || introduction.is_none()
                || comm.is_some()
                || !refusals.is_empty()
                || !footprint.is_empty()
                || !predecessors.is_empty()
                || firing >= attempts
            {
                return Err(malformed());
            }
        }
        if precharged && !budget_v5 {
            return Err(malformed());
        }
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5; recording format
        // F6): the completion tag 3 is a version 4 tag. Its row has an introduction link, COMM
        // tag 0, no refusals and a Produce source with no peeks.
        if completion == RSpaceOperationCompletion::NativeStored
            && (version != WireVersion::V4
                || comm.is_some()
                || !refusals.is_empty()
                || consume_peeks.is_some()
                || !matches!(source, NativeOperationSource::Produce(_)))
        {
            return Err(malformed());
        }
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording format
        // F7, L1): a truncated row needs the refused event of its recording and completes
        // `Rejected`; an absent introduction has no COMM and no refusals; refusals with `Rejected`
        // are on a Produce row under a refused event only. A version 4 budget recording has no
        // refused event, so it pairs with no truncated row.
        let rejected = matches!(completion, RSpaceOperationCompletion::Rejected);
        let truncated =
            introduction.is_none() || comm.as_ref().is_some_and(|comm| comm.observation.is_none());
        let produce = matches!(source, NativeOperationSource::Produce(_));
        if (truncated && !(limited && rejected))
            || (introduction.is_none() && (comm.is_some() || !refusals.is_empty()))
            || (rejected && !refusals.is_empty() && !(limited && produce))
        {
            return Err(malformed());
        }
        let budget_start = bounded_count(wire.u64()?, limits.budget.attempts)?;
        let budget_end = bounded_count(wire.u64()?, limits.budget.attempts)?;
        operations.push(NativeOperationRecord {
            occurrence,
            source,
            consume_peeks,
            footprint: footprint.into(),
            predecessors: predecessors.into(),
            introduction,
            comm,
            // Added by G3 (DR-135, S4).
            refusals,
            completion,
            budget_start,
            budget_end,
        });
    }
    wire.finish()?;
    Ok(operations.into())
}

#[cfg(test)]
mod tests {
    use models::rust::cost_protocol_limits::offered_funded_v6_limits;

    use super::*;
    // Added by the ca-canary merge of 2026-11-28 (group C, option G; C1 owner-table switch): the
    // production limits of the room-64 test.
    use crate::rust::interpreter::accounting::native_phlo_rules::NativePhloPurseLimits;
    // Changed by the ca-canary merge of 2026-11-28 (group C, option G; C1 owner-table switch): the
    // owner table holds custody keys, so the tests build no signature. The imports were:
    // // Added by G3 (DR-135, S4): the owner table holds ground signatures.
    // use crate::rust::interpreter::accounting::authority::sig_to_cost_signature;
    // use crate::rust::interpreter::accounting::Sig;
    use crate::rust::interpreter::accounting::native_phlo_rules::NativePhloRegionLimits;

    fn limits() -> NativeRecordingWireLimits {
        NativeRecordingWireLimits {
            wire: PhloWireLimits {
                total_bytes: 16_384,
                field_bytes: 4_096,
            },
            budget: NativeBudgetTraceLimits {
                attempts: 8,
                path_segments: 4,
                regions: NativePhloRegionLimits {
                    regions: 8,
                    encoded_authority_bytes: 4_096,
                },
            },
            operations: 8,
            source_entries: 32,
            footprint_entries: 16,
            footprint_bytes: 256,
            predecessor_edges: 16,
            total_path_segments: 64,
        }
    }

    /// A recording whose trie holds the paths [(7, 8)] and [(7, 9)] in wire
    /// order: the attempt, then the retry.
    /// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S2 (b), point 5): the version 4
    /// bytes of `recording`, in the layout of the encoder without the step-6 fields of each attempt
    /// (the scope flag and the firing field) and without the refused event, under the version 4
    /// domain. The attempts of `recording` have no scope and no plan, as every version 4 attempt.
    fn budget_v4_bytes(recording: &NativeBudgetRecording) -> Vec<u8> {
        let limits = limits();
        let mut wire = Writer {
            wire: PhloWireEncoder::new(limits.wire),
        };
        wire.bytes(BUDGET_DOMAIN_V4).expect("the domain fits");
        wire.bytes(&recording.session).expect("the session fits");
        wire.u64(recording.used).expect("the total fits");
        let count = length(recording.attempts.len()).expect("an attempt count");
        wire.u64(count).expect("the attempt count fits");
        let paths = recording.paths.as_ref();
        let mut previous = PathId::ROOT;
        let mut restorations = 0;
        for attempt in recording.attempts.iter() {
            assert!(attempt.scope.is_none() && attempt.firing.is_none());
            write_occurrence_delta(
                &mut wire,
                paths,
                &attempt.occurrence,
                previous,
                limits.budget,
            )
            .expect("the occurrence encodes");
            previous = attempt.occurrence.path;
            // Changed by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution): version
            // 4 has no mask. It was:
            // write_observation(&mut wire, &attempt.observation).expect("the observation encodes");
            write_observation(&mut wire, &attempt.observation, false)
                .expect("the observation encodes");
            wire.u8(decision_tag(attempt).expect("a decision"))
                .expect("the decision fits");
            // Changed by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution). It was:
            // write_restorations(&mut wire, attempt, &mut restorations, limits)
            //     .expect("the restorations encode");
            write_restorations(&mut wire, attempt, &mut restorations, limits, false)
                .expect("the restorations encode");
        }
        let count = length(recording.retries.len()).expect("a retry count");
        wire.u64(count).expect("the retry count fits");
        for retry in recording.retries.iter() {
            write_occurrence_delta(&mut wire, paths, &retry.occurrence, previous, limits.budget)
                .expect("the occurrence encodes");
            previous = retry.occurrence.path;
            // Changed by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution). It was:
            // write_observation(&mut wire, &retry.observation).expect("the observation encodes");
            write_observation(&mut wire, &retry.observation, false)
                .expect("the observation encodes");
            let accepted = length(retry.accepted_attempt).expect("an attempt index");
            wire.u64(accepted).expect("the attempt index fits");
            let fresh = length(retry.fresh_before).expect("an attempt bound");
            wire.u64(fresh).expect("the attempt bound fits");
        }
        write_owner_table(&mut wire, &recording.owner_table, limits).expect("the table encodes");
        wire.finish()
    }

    fn recording() -> NativeBudgetRecording {
        let mut paths = NativePathTrie::new(limits().budget.path_segments);
        let first = paths.intern(PathId::ROOT, &[(7, 8)]).expect("path fits");
        let second = paths.intern(PathId::ROOT, &[(7, 9)]).expect("path fits");
        let observation = Arc::new(ByteObservation {
            event_id: [2; 32],
            kind: AuthorityByteEventKind::ProduceIntroduction,
            authority: CostAuthority::default(),
            measurement: Some(ByteCharge {
                introduction_bytes: 3,
                transfer_bytes: 4,
                trace_bytes: 5,
            }),
            legacy_amount: None,
            // Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution).
            data_only: Vec::new(),
        });
        NativeBudgetRecording {
            session: [1; 32],
            attempts: vec![NativeBudgetAttempt {
                // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S2 (b), point 5).
                scope: None,
                firing: None,
                occurrence: NativeBudgetOccurrence {
                    session: [1; 32],
                    path: first,
                    stage: NativeAttemptStage::ProduceIntroduction,
                },
                observation: Arc::clone(&observation),
                granted: true,
                // Added by G3 (DR-135, S4).
                owner_refused: false,
                // Added by G3 (DR-135, S4 review).
                restorations: Arc::from([]),
            }]
            .into(),
            retries: vec![NativeBudgetRetry {
                occurrence: NativeBudgetOccurrence {
                    session: [1; 32],
                    path: second,
                    stage: NativeAttemptStage::ProduceIntroduction,
                },
                observation,
                accepted_attempt: 0,
                fresh_before: 1,
            }]
            .into(),
            used: 12,
            paths: Arc::new(paths),
            // Added by G3 (DR-135, S4).
            owner_table: Arc::from([]),
            // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a).
            limit: None,
            budget_v5: false,
        }
    }

    /// Journal rows whose paths are nodes of the trie of [`recording`].
    fn journal(recording: &NativeBudgetRecording) -> Arc<[NativeOperationRecord]> {
        let node = |path: &[(u64, u64)]| recording.paths.find(path).expect("fixture path");
        let first = NativeOperationRecord {
            occurrence: NativeOperationOccurrence {
                session: [1; 32],
                path: node(&[(7, 8)]),
            },
            source: NativeOperationSource::Produce(NativeProduceSource {
                channel: [3; 32],
                hash: [4; 32],
                persistent: true,
            }),
            consume_peeks: None,
            footprint: vec![Arc::from(&b"channel"[..])].into(),
            predecessors: Arc::from([]),
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the link is optional (F7). It was:
            // introduction: NativeObservationLink::Attempt(0),
            introduction: Some(NativeObservationLink::Attempt(0)),
            comm: None,
            // Added by G3 (DR-135, S4).
            refusals: Arc::from([]),
            completion: RSpaceOperationCompletion::Stored,
            budget_start: 0,
            budget_end: 1,
        };
        let produce = NativeProduceSource {
            channel: [5; 32],
            hash: [6; 32],
            persistent: false,
        };
        let consume = NativeConsumeSource {
            channels: vec![[3; 32]].into(),
            hash: [7; 32],
            persistent: false,
        };
        let second = NativeOperationRecord {
            occurrence: NativeOperationOccurrence {
                session: [1; 32],
                path: node(&[(7, 9)]),
            },
            source: NativeOperationSource::Consume(consume.clone()),
            consume_peeks: Some(vec![0].into()),
            footprint: vec![Arc::from(&b"channel-2"[..])].into(),
            predecessors: vec![0].into(),
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the link is optional (F7). It was:
            // introduction: NativeObservationLink::Retry(0),
            introduction: Some(NativeObservationLink::Retry(0)),
            comm: Some(NativeCommRecord {
                source: Arc::new(NativeCommSource {
                    consume,
                    produces: vec![produce.clone()].into(),
                    peeks: vec![0].into(),
                    repetitions: vec![(produce, -2)].into(),
                }),
                // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the link is optional (F7). It was:
                // observation: NativeObservationLink::Attempt(0),
                observation: Some(NativeObservationLink::Attempt(0)),
            }),
            // Added by G3 (DR-135, S4).
            refusals: Arc::from([]),
            completion: RSpaceOperationCompletion::Matched,
            budget_start: 1,
            budget_end: 1,
        };
        vec![first, second].into()
    }

    /// Added by G3 (DR-135, S4): the version 2 encoder of a recording, as it
    /// stood before version 3. The decision byte is `decision_tag`, which is
    /// the version 2 byte for every attempt that is not owner-refused.
    fn v2_recording_bytes(recording: &NativeBudgetRecording) -> Vec<u8> {
        let mut wire = Writer {
            wire: PhloWireEncoder::new(limits().wire),
        };
        wire.bytes(BUDGET_DOMAIN_V2).expect("domain");
        wire.bytes(&recording.session).expect("session");
        wire.u64(recording.used).expect("usage");
        wire.u64(recording.attempts.len() as u64).expect("count");
        let paths = recording.paths.as_ref();
        let mut previous = PathId::ROOT;
        for attempt in recording.attempts.iter() {
            write_occurrence_delta(
                &mut wire,
                paths,
                &attempt.occurrence,
                previous,
                limits().budget,
            )
            .expect("occurrence");
            previous = attempt.occurrence.path;
            // Changed by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution): version
            // 2 has no mask. It was:
            // write_observation(&mut wire, &attempt.observation).expect("observation");
            write_observation(&mut wire, &attempt.observation, false).expect("observation");
            wire.u8(decision_tag(attempt).expect("decision"))
                .expect("decision byte");
        }
        wire.u64(recording.retries.len() as u64).expect("count");
        for retry in recording.retries.iter() {
            write_occurrence_delta(
                &mut wire,
                paths,
                &retry.occurrence,
                previous,
                limits().budget,
            )
            .expect("occurrence");
            previous = retry.occurrence.path;
            // Changed by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution). It was:
            // write_observation(&mut wire, &retry.observation).expect("observation");
            write_observation(&mut wire, &retry.observation, false).expect("observation");
            wire.u64(retry.accepted_attempt as u64).expect("attempt");
            wire.u64(retry.fresh_before as u64).expect("fresh");
        }
        wire.finish()
    }

    /// Added by G3 (DR-135, S4): the version 2 encoder of a journal, as it
    /// stood before version 3. It writes no refusals.
    fn v2_journal_bytes(rows: &[NativeOperationRecord], paths: &NativePathTrie) -> Vec<u8> {
        let limits = limits();
        let mut wire = Writer {
            wire: PhloWireEncoder::new(limits.wire),
        };
        wire.bytes(JOURNAL_DOMAIN_V2).expect("domain");
        wire.u64(rows.len() as u64).expect("count");
        let mut sources = 0;
        let mut previous = PathId::ROOT;
        for row in rows {
            wire.bytes(&row.occurrence.session).expect("session");
            write_path_delta(&mut wire, paths, row.occurrence.path, previous, 4).expect("path");
            previous = row.occurrence.path;
            match &row.source {
                NativeOperationSource::Produce(source) => {
                    wire.u8(0).expect("tag");
                    write_produce(&mut wire, source).expect("produce");
                }
                NativeOperationSource::Consume(source) => {
                    wire.u8(1).expect("tag");
                    write_consume(&mut wire, source, &mut sources, limits).expect("consume");
                }
            }
            match &row.consume_peeks {
                None => wire.u8(0).expect("tag"),
                Some(peeks) => {
                    wire.u8(1).expect("tag");
                    wire.u64(peeks.len() as u64).expect("count");
                    for &index in peeks.iter() {
                        write_i32(&mut wire, index).expect("peek");
                    }
                }
            }
            wire.u64(row.footprint.len() as u64).expect("count");
            for channel in row.footprint.iter() {
                wire.bytes(channel).expect("channel");
            }
            wire.u64(row.predecessors.len() as u64).expect("count");
            for &index in row.predecessors.iter() {
                wire.u64(index as u64).expect("predecessor");
            }
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the link is optional (F7). It was:
            // write_link(&mut wire, row.introduction).expect("link");
            write_link(
                &mut wire,
                row.introduction
                    .expect("a version 2 row has an introduction"),
            )
            .expect("link");
            match &row.comm {
                None => wire.u8(0).expect("tag"),
                Some(comm) => {
                    wire.u8(1).expect("tag");
                    write_comm(&mut wire, comm, &mut sources, limits).expect("comm");
                }
            }
            wire.u8(completion_tag(row.completion)).expect("completion");
            wire.u64(row.budget_start as u64).expect("start");
            wire.u64(row.budget_end as u64).expect("end");
        }
        wire.finish()
    }

    // Changed by the ca-canary merge of 2026-11-28 (group C, option G; C1 owner-table switch): the
    // owner table holds custody keys, not signatures, so no test builds a ground signature. It was:
    // /// Added by G3 (DR-135, S4): a ground signature of the owner table.
    // fn ground(byte: u8) -> CostSignature {
    //     sig_to_cost_signature(&Sig::Ground(vec![byte])).expect("a ground signature")
    // }

    /// Added by the ca-canary merge of 2026-11-28 (group C, option G; C1 owner-table switch): the
    /// custody key with `index` as its last eight bytes, so a larger index gives a larger key.
    fn ascending_custody(index: usize) -> [u8; 32] {
        let mut custody = [0; 32];
        custody[24..].copy_from_slice(&u64::try_from(index).expect("a small index").to_be_bytes());
        custody
    }

    /// Added by G3 (DR-135, S4): the canonical fixture with an owner table of
    /// two purses and two refused COMMs on its produce row.
    fn owner_fixture() -> (NativeBudgetRecording, Arc<[NativeOperationRecord]>) {
        let mut recording = recording();
        // Changed by the ca-canary merge of 2026-11-28 (group C, option G; C1 owner-table switch):
        // the entries are keyed by custody and carry a funded byte, one of each value. It was:
        // recording.owner_table = vec![
        //     OwnerTableEntry {
        //         signature: ground(1),
        //         // Changed by the dev merge of 2026-11-18 (DR-138 item 22): token amounts are U256
        //         // (D1), so the literal amounts widen. It was: `budget: 40,`
        //         budget: U256::from_u64(40),
        //     },
        //     OwnerTableEntry {
        //         signature: ground(2),
        //         // Changed by the dev merge of 2026-11-18 (DR-138 item 22): token amounts are U256
        //         // (D1), so the literal amounts widen. It was: `budget: 0,`
        //         budget: U256::ZERO,
        //     },
        // ]
        // .into();
        recording.owner_table = vec![
            ([1; 32], OwnerTableEntry {
                budget: U256::from_u64(40),
                funded: true,
            }),
            ([2; 32], OwnerTableEntry {
                budget: U256::ZERO,
                funded: false,
            }),
        ]
        .into();
        let mut rows = journal(&recording).to_vec();
        let NativeOperationSource::Produce(produce) = rows[0].source.clone() else {
            unreachable!("the first fixture row is a produce")
        };
        let refusal = |hash: u8, position: usize| NativeRefusal {
            source: Arc::new(NativeCommSource {
                consume: NativeConsumeSource {
                    channels: vec![produce.channel].into(),
                    hash: [hash; 32],
                    persistent: false,
                },
                produces: vec![produce.clone()].into(),
                peeks: Arc::from([]),
                repetitions: Arc::from([]),
            }),
            position,
        };
        rows[0].refusals = vec![refusal(8, 1), refusal(9, 1)].into();
        (recording, rows.into())
    }

    /// Added by G3 (DR-135, S4): an owner-refused introduction keeps its
    /// decision on the wire, and its journal row is the `Rejected` row of a
    /// denied introduction (R8). Version 2 rejects the decision byte 2.
    #[test]
    fn owner_refused_introduction_roundtrips_on_the_wire() {
        let mut original = recording();
        let mut attempts = original.attempts.to_vec();
        attempts[0].granted = false;
        attempts[0].owner_refused = true;
        original.attempts = attempts.into();
        original.retries = Arc::from([]);
        let bytes = encode_native_budget_recording(&original, limits()).expect("v3 encodes");
        let mut decoded = decode_native_budget_recording(&bytes, limits()).expect("v3 decodes");
        assert_eq!(decoded.attempts.as_ref(), original.attempts.as_ref());
        assert!(decoded.attempts[0].owner_refused && !decoded.attempts[0].granted);
        assert_eq!(
            encode_native_budget_recording(&decoded, limits()).expect("v3 encodes"),
            bytes
        );
        assert!(decode_native_budget_recording(&v2_recording_bytes(&original), limits()).is_err());
        let mut row = journal(&original)[0].clone();
        row.completion = RSpaceOperationCompletion::Rejected;
        let rows: Arc<[NativeOperationRecord]> = vec![row].into();
        let bytes =
            encode_native_operation_journal(&rows, &original.paths, limits()).expect("v3 encodes");
        let decoded_rows =
            decode_native_operation_journal(&bytes, &mut decoded, limits()).expect("v3 decodes");
        assert_eq!(decoded_rows.as_ref(), rows.as_ref());
        let mut both = original.attempts.to_vec();
        both[0].granted = true;
        original.attempts = both.into();
        assert!(encode_native_budget_recording(&original, limits()).is_err());
    }

    // Changed by the ca-canary merge of 2026-11-28 (group C, option G; C1 owner-table switch): the
    // entries carry no signature, so the non-canonical signature case is gone; the custody and
    // funded-byte cases are the C1 decoder tests below. The doc was:
    // /// Added by G3 (DR-135, S4): version 3 carries the owner table after the
    // /// retries and the refused COMMs after the COMM of each row, and both
    // /// round-trip to the same bytes. A non-canonical signature or a table
    // /// above the bound fails in the encoder and in the decoder.
    /// Added by G3 (DR-135, S4): version 3 carries the owner table after the
    /// retries and the refused COMMs after the COMM of each row, and both
    /// round-trip to the same bytes. A table above the bound fails in the
    /// encoder and in the decoder.
    #[test]
    fn owner_table_and_refusals_roundtrip_v3() {
        let (original, rows) = owner_fixture();
        let bytes = encode_native_budget_recording(&original, limits()).expect("v3 encodes");
        let mut decoded = decode_native_budget_recording(&bytes, limits()).expect("v3 decodes");
        assert_eq!(decoded.owner_table.as_ref(), original.owner_table.as_ref());
        assert_eq!(
            encode_native_budget_recording(&decoded, limits()).expect("v3 encodes"),
            bytes
        );
        let journal_bytes =
            encode_native_operation_journal(&rows, &original.paths, limits()).expect("v3 encodes");
        let decoded_rows = decode_native_operation_journal(&journal_bytes, &mut decoded, limits())
            .expect("v3 decodes");
        assert_eq!(decoded_rows.as_ref(), rows.as_ref());
        assert_eq!(decoded_rows[0].refusals.len(), 2);
        assert_eq!(
            encode_native_operation_journal(&decoded_rows, &decoded.paths, limits())
                .expect("v3 encodes"),
            journal_bytes
        );

        // Changed by the ca-canary merge of 2026-11-28 (group C, option G; C1 owner-table switch):
        // an entry carries no signature, so no entry can be non-canonical. The case was:
        // let pair = |left: u8, right: u8| CostSignature {
        //     value: Some(models::rhoapi::cost_signature::Value::Compound(
        //         models::rhoapi::CostSignatureCompound {
        //             elements: vec![ground(left), ground(right)],
        //         },
        //     )),
        // };
        // let unsorted = [pair(1, 2), pair(2, 1)]
        //     .into_iter()
        //     .find(|signature| canonical_cost_signature(signature).is_err())
        //     .expect("one order of a pair is not canonical");
        // let mut forged = original.clone();
        // forged.owner_table = vec![OwnerTableEntry {
        //     signature: unsorted.clone(),
        //     // Changed by the dev merge of 2026-11-18 (DR-138 item 22): token amounts are U256 (D1),
        //     // so the literal amounts widen. It was: `budget: 1,`
        //     budget: U256::ONE,
        // }]
        // .into();
        // assert!(encode_native_budget_recording(&forged, limits()).is_err());
        // let mut writer = Writer {
        //     wire: PhloWireEncoder::new(limits().wire),
        // };
        // writer.u64(1).expect("count");
        // writer.bytes(&unsorted.encode_to_vec()).expect("signature");
        // writer.u64(1).expect("budget");
        // let table = writer.finish();
        // let mut reader = Reader::new(&table, limits().wire).expect("reader opens");
        // assert!(read_owner_table(&mut reader, limits()).is_err());

        let mut long = original.clone();
        // Changed by the ca-canary merge of 2026-11-28 (group C, option G; C1 owner-table switch):
        // the entries are keyed by ascending custody keys, so only the bound fails. It was:
        // long.owner_table = (0..=limits().budget.regions.regions)
        //     .map(|index| OwnerTableEntry {
        //         signature: ground(index as u8),
        //         // Changed by the dev merge of 2026-11-18 (DR-138 item 22): token amounts are U256
        //         // (D1), so the literal amounts widen. It was: `budget: 1,`
        //         budget: U256::ONE,
        //     })
        //     .collect::<Vec<_>>()
        //     .into();
        long.owner_table = (0..=limits().budget.regions.regions)
            .map(|index| {
                (ascending_custody(index), OwnerTableEntry {
                    budget: U256::ONE,
                    funded: false,
                })
            })
            .collect::<Vec<_>>()
            .into();
        assert!(encode_native_budget_recording(&long, limits()).is_err());
        let mut tight = limits();
        tight.budget.regions.regions = 1;
        assert!(decode_native_budget_recording(&bytes, tight).is_err());
    }

    /// Added by the ca-canary merge of 2026-11-28 (group C, option G; C1 owner-table switch;
    /// recording-format revision 2, G test list): a table at room 64 encodes in 8 + 64 × 81 = 5,192
    /// bytes, as an entry is a custody field of 40 bytes, a budget field of 40 bytes and a funded
    /// byte. `evidence_header_bytes` counts the recording with that table exactly, and its evidence
    /// is admitted at `used = 0` under every component of the evidence limits of the production
    /// wire limits.
    #[test]
    fn owner_table_without_signatures_fits_at_room_64() {
        const ROOM: usize = 64;
        const ENTRY_BYTES: usize = 40 + 40 + 1;
        let table: Vec<([u8; 32], OwnerTableEntry)> = (0..ROOM)
            .map(|index| {
                (ascending_custody(index), OwnerTableEntry {
                    budget: U256::MAX,
                    funded: index % 2 == 0,
                })
            })
            .collect();
        let protocol = offered_funded_v6_limits();
        assert_eq!(protocol.envelope.payload.funding.sources, ROOM);
        let production = NativeRecordingWireLimits {
            wire: PhloWireLimits {
                total_bytes: protocol.evidence.field_bytes,
                field_bytes: protocol.evidence.field_bytes,
            },
            budget: NativeBudgetTraceLimits {
                attempts: protocol.deploy_log_events,
                path_segments: 1_024,
                regions: NativePhloRegionLimits {
                    regions: protocol.envelope.payload.funding.authority_nodes,
                    // Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md
                    // section 3.3): the funding-case limits retire with the native evidence
                    // sections; the bound keeps its value (casper production_limits.rs
                    // `V6_ENCODED_AUTHORITY_BYTES`). It was:
                    // encoded_authority_bytes: protocol.funding_case.key_bytes,
                    encoded_authority_bytes: 262_144,
                },
            },
            operations: protocol.deploy_log_events,
            source_entries: protocol.deploy_log_items,
            footprint_entries: protocol.deploy_log_items,
            footprint_bytes: protocol.evidence.field_bytes,
            predecessor_edges: protocol.deploy_log_items,
            total_path_segments: protocol.deploy_log_items,
        };
        let mut writer = Writer {
            wire: PhloWireEncoder::new(production.wire),
        };
        write_owner_table(&mut writer, &table, production).expect("a table at room 64 encodes");
        assert_eq!(writer.finish().len(), 8 + ROOM * ENTRY_BYTES);
        let recording = NativeBudgetRecording {
            session: [3; 32],
            attempts: Arc::from([]),
            retries: Arc::from([]),
            used: 0,
            paths: Arc::new(NativePathTrie::new(production.budget.path_segments)),
            owner_table: table.clone().into(),
            limit: Some(RefusedEvent::Start { source: [4; 32] }),
            budget_v5: true,
        };
        let bytes =
            encode_native_budget_recording(&recording, production).expect("the recording encodes");
        let (recording_bytes, operation_bytes) =
            evidence_header_bytes(table.iter().map(|(_, entry)| entry));
        assert_eq!(
            u64::try_from(bytes.len()).expect("a small encoding"),
            recording_bytes
        );
        let decoded =
            decode_native_budget_recording(&bytes, production).expect("the recording decodes");
        assert_eq!(decoded.owner_table.as_ref(), table.as_slice());
        let base = super::super::EvidenceUse {
            recording_bytes,
            operation_bytes,
            ..super::super::EvidenceUse::default()
        };
        let evidence_limits = super::super::EvidenceUse::limits(
            production,
            protocol.deploy_log_events,
            protocol.deploy_log_bytes,
            production.budget.regions,
            NativePhloPurseLimits {
                bindings: protocol.envelope.payload.funding.authority_nodes,
                // Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section
                // 3.3): the funding-case limits retire with the native evidence sections; the test
                // keeps the value. It was:
                // encoded_binding_bytes: protocol.funding_case.custody_bytes,
                encoded_binding_bytes: 131_072,
            },
        );
        assert!(super::super::EvidenceUse::default().admits(&base, &evidence_limits));
    }

    /// Added by the ca-canary merge of 2026-11-28 (group C, option G; C1 owner-table switch;
    /// recording-format revision 2, G test list): custody keys that descend or repeat fail in the
    /// decoder and in the encoder, while the same entries in ascending order decode.
    #[test]
    fn owner_table_decoder_rejects_unsorted_custody() {
        let entry = |funded: bool| OwnerTableEntry {
            budget: U256::ONE,
            funded,
        };
        let raw = |custodies: [[u8; 32]; 2]| {
            let mut writer = Writer {
                wire: PhloWireEncoder::new(limits().wire),
            };
            writer.u64(2).expect("count");
            for custody in custodies {
                writer.bytes(&custody).expect("custody");
                writer.bytes(&U256::ONE.to_be_bytes()).expect("budget");
                writer.u8(0).expect("funded");
            }
            writer.finish()
        };
        let read = |bytes: Vec<u8>| {
            let mut reader = Reader::new(&bytes, limits().wire).expect("reader opens");
            read_owner_table(&mut reader, limits()).map(|table| table.to_vec())
        };
        assert_eq!(
            read(raw([[1; 32], [2; 32]])).expect("ascending custody keys decode"),
            vec![([1; 32], entry(false)), ([2; 32], entry(false))]
        );
        assert!(read(raw([[2; 32], [1; 32]])).is_err());
        assert!(read(raw([[1; 32], [1; 32]])).is_err());
        let (mut recording, _) = owner_fixture();
        recording.owner_table = vec![([2; 32], entry(false)), ([1; 32], entry(true))].into();
        assert!(encode_native_budget_recording(&recording, limits()).is_err());
    }

    /// Added by the ca-canary merge of 2026-11-28 (group C, option G; C1 owner-table switch;
    /// recording-format revision 2, G test list): the funded byte decodes from 0 and 1 only.
    #[test]
    fn owner_table_decoder_rejects_a_funded_byte_other_than_0_or_1() {
        let read = |funded: u8| {
            let mut writer = Writer {
                wire: PhloWireEncoder::new(limits().wire),
            };
            writer.u64(1).expect("count");
            writer.bytes(&[1; 32]).expect("custody");
            writer.bytes(&U256::ONE.to_be_bytes()).expect("budget");
            writer.u8(funded).expect("funded");
            let bytes = writer.finish();
            let mut reader = Reader::new(&bytes, limits().wire).expect("reader opens");
            read_owner_table(&mut reader, limits())
                .map(|table| table.first().map(|(_, entry)| entry.funded))
        };
        assert_eq!(read(0).expect("byte 0 decodes"), Some(false));
        assert_eq!(read(1).expect("byte 1 decodes"), Some(true));
        for funded in [2, 0x80, u8::MAX] {
            assert!(read(funded).is_err(), "funded byte {funded}");
        }
    }

    /// Added by the ca-canary merge of 2026-11-28 (group C, option G; C1 owner-table switch): a
    /// version 4 entry carries a signature and no custody key, so a version 4 recording decodes
    /// only with an empty owner table.
    #[test]
    fn budget_v4_decodes_only_an_empty_owner_table() {
        let original = recording();
        assert!(original.owner_table.is_empty());
        let empty = decode_native_budget_recording(&budget_v4_bytes(&original), limits())
            .expect("a version 4 recording with an empty table decodes");
        assert!(empty.owner_table.is_empty());
        let (listed, _) = owner_fixture();
        assert!(!listed.owner_table.is_empty());
        assert!(decode_native_budget_recording(&budget_v4_bytes(&listed), limits()).is_err());
    }

    /// Added by G3 (DR-135, S4 review): the attempt of a peek COMM carries
    /// the introductions of its restorations in version 3 (R9). Only a COMM
    /// attempt restores data, and each restoration is a produce
    /// introduction. Version 2 has no restorations.
    #[test]
    fn comm_restorations_roundtrip_v3() {
        let mut original = recording();
        let restoration = Arc::clone(&original.attempts[0].observation);
        let mut comm_observation = restoration.as_ref().clone();
        comm_observation.kind = AuthorityByteEventKind::Comm;
        let mut attempts = original.attempts.to_vec();
        attempts[0].occurrence.stage = NativeAttemptStage::Comm;
        attempts[0].observation = Arc::new(comm_observation);
        attempts[0].restorations = vec![Arc::clone(&restoration)].into();
        original.attempts = attempts.into();
        original.retries = Arc::from([]);
        let bytes = encode_native_budget_recording(&original, limits()).expect("v3 encodes");
        let decoded = decode_native_budget_recording(&bytes, limits()).expect("v3 decodes");
        assert_eq!(decoded.attempts.as_ref(), original.attempts.as_ref());
        assert_eq!(decoded.attempts[0].restorations.len(), 1);
        assert_eq!(
            encode_native_budget_recording(&decoded, limits()).expect("v3 encodes"),
            bytes
        );
        let mut wrong_kind = original.clone();
        let mut attempts = wrong_kind.attempts.to_vec();
        attempts[0].restorations = vec![Arc::clone(&attempts[0].observation)].into();
        wrong_kind.attempts = attempts.into();
        assert!(encode_native_budget_recording(&wrong_kind, limits()).is_err());
        let mut introduction = recording();
        let mut attempts = introduction.attempts.to_vec();
        attempts[0].restorations = vec![restoration].into();
        introduction.attempts = attempts.into();
        assert!(encode_native_budget_recording(&introduction, limits()).is_err());
        let mut many = original.clone();
        let mut attempts = many.attempts.to_vec();
        let restoration = Arc::clone(&attempts[0].restorations[0]);
        attempts[0].restorations = vec![restoration; limits().budget.attempts + 1].into();
        many.attempts = attempts.into();
        assert!(encode_native_budget_recording(&many, limits()).is_err());
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the decoder refuses budget
    // recordings of versions 1-3 (D5), so this test of their decoding becomes a refusal test of
    // versions 2 and 3 and a test of the version 2 journal, which still decodes (D10).
    // /// Added by G3 (DR-135, S4): the recordings and journals of versions 1
    // /// and 2 still decode, with no owner table and no refusals.
    // #[test]
    // fn v1_and_v2_recordings_still_decode() {
    //     let original = recording();
    //     let mut decoded = decode_native_budget_recording(&v2_recording_bytes(&original), limits())
    //         .expect("v2 decodes");
    //     assert_eq!(decoded.attempts.as_ref(), original.attempts.as_ref());
    //     assert_eq!(
    //         decoded.retries[0].occurrence,
    //         original.retries[0].occurrence
    //     );
    //     assert_eq!(decoded.paths, original.paths);
    //     assert!(decoded.owner_table.is_empty());
    //     let rows = journal(&original);
    //     let decoded_rows = decode_native_operation_journal(
    //         &v2_journal_bytes(&rows, &original.paths),
    //         &mut decoded,
    //         limits(),
    //     )
    //     .expect("v2 decodes");
    //     assert_eq!(decoded_rows.as_ref(), rows.as_ref());
    //     assert!(decoded_rows.iter().all(|row| row.refusals.is_empty()));
    //     assert_eq!(
    //         encode_native_budget_recording(&decoded, limits()).expect("v3 encodes"),
    //         encode_native_budget_recording(&original, limits()).expect("v3 encodes")
    //     );
    // }
    /// Added by the dev merge of 2026-11-18 (DR-138 item 22): the decoder refuses budget
    /// recordings of versions 2 and 3 (D5). The recording has an empty owner table, so its
    /// version 3 bytes are its version 4 bytes with the version 3 domain, and the domain alone
    /// makes the decoder refuse them.
    #[test]
    fn recordings_before_version_4_are_refused() {
        let original = recording();
        assert!(original.owner_table.is_empty());
        assert!(decode_native_budget_recording(&v2_recording_bytes(&original), limits()).is_err());
        let current = encode_native_budget_recording(&original, limits()).expect("v4 encodes");
        assert!(decode_native_budget_recording(&current, limits()).is_ok());
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the current
        // recording opens with the version 5 domain. It was:
        // assert_eq!(BUDGET_DOMAIN_V3.len(), BUDGET_DOMAIN_V4.len());
        // let at = current
        //     .windows(BUDGET_DOMAIN_V4.len())
        //     .position(|window| window == BUDGET_DOMAIN_V4)
        //     .expect("the v4 domain opens the recording");
        assert_eq!(BUDGET_DOMAIN_V3.len(), BUDGET_DOMAIN_V5.len());
        let at = current
            .windows(BUDGET_DOMAIN_V5.len())
            .position(|window| window == BUDGET_DOMAIN_V5)
            .expect("the v5 domain opens the recording");
        let mut v3 = current.clone();
        v3[at..at + BUDGET_DOMAIN_V3.len()].copy_from_slice(BUDGET_DOMAIN_V3);
        assert!(decode_native_budget_recording(&v3, limits()).is_err());
    }

    /// Added by the dev merge of 2026-11-18 (DR-138 item 22): the operation journal keeps its
    /// version 3 format and its readers of versions 1 and 2 (D10), so a version 2 journal still
    /// decodes against the current recording, with no refusals.
    #[test]
    fn v2_journals_still_decode() {
        let original = recording();
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording
        // format F7): a version 5 budget pairs only with a version 4 journal, so the version 2
        // journal decodes against the version 4 bytes of the recording: its version 5 bytes without
        // the final presence byte, with the version 4 domain. It was:
        // let bytes = encode_native_budget_recording(&original, limits()).expect("v4 encodes");
        // Changed by the ca-canary merge of 2026-11-25 (DR-140; step 6; S2 (b), point 5): version 5
        // also carries the step-6 fields of each attempt, so the version 4 bytes come from
        // `budget_v4_bytes`. It was:
        // let current = encode_native_budget_recording(&original, limits()).expect("v5 encodes");
        // let at = current
        //     .windows(BUDGET_DOMAIN_V5.len())
        //     .position(|window| window == BUDGET_DOMAIN_V5)
        //     .expect("the v5 domain opens the recording");
        // let mut bytes = current[..current.len() - 1].to_vec();
        // bytes[at..at + BUDGET_DOMAIN_V4.len()].copy_from_slice(BUDGET_DOMAIN_V4);
        let bytes = budget_v4_bytes(&original);
        let mut decoded = decode_native_budget_recording(&bytes, limits()).expect("v4 decodes");
        let rows = journal(&original);
        let decoded_rows = decode_native_operation_journal(
            &v2_journal_bytes(&rows, &original.paths),
            &mut decoded,
            limits(),
        )
        .expect("v2 decodes");
        assert_eq!(decoded_rows.as_ref(), rows.as_ref());
        assert!(decoded_rows.iter().all(|row| row.refusals.is_empty()));
    }

    #[test]
    fn canonical_recording_and_journal_round_trip() {
        let original = recording();
        let bytes = encode_native_budget_recording(&original, limits()).unwrap();
        let mut decoded = decode_native_budget_recording(&bytes, limits()).unwrap();
        assert_eq!(decoded.session, original.session);
        assert_eq!(decoded.used, original.used);
        assert_eq!(decoded.attempts.as_ref(), original.attempts.as_ref());
        assert_eq!(
            decoded.retries[0].occurrence,
            original.retries[0].occurrence
        );
        assert_eq!(
            decoded.retries[0].observation,
            original.retries[0].observation
        );
        assert_eq!(decoded.paths, original.paths);
        assert_eq!(
            encode_native_budget_recording(&decoded, limits()).unwrap(),
            bytes
        );
        let rows = journal(&original);
        let bytes = encode_native_operation_journal(&rows, &original.paths, limits()).unwrap();
        let decoded_rows = decode_native_operation_journal(&bytes, &mut decoded, limits()).unwrap();
        assert_eq!(decoded_rows.as_ref(), rows.as_ref());
        assert_eq!(decoded.paths, original.paths);
        assert_eq!(
            encode_native_operation_journal(&decoded_rows, &decoded.paths, limits()).unwrap(),
            bytes
        );
    }

    #[test]
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the decoder refuses the version 1
    // recording (D5), so the test checks the refusal. It was: `fn
    // historical_recording_decodes_and_noncanonical_delta_is_rejected() {`
    fn historical_recording_is_refused_and_noncanonical_delta_is_rejected() {
        let original = recording();
        let mut writer = Writer {
            wire: PhloWireEncoder::new(limits().wire),
        };
        writer.bytes(BUDGET_DOMAIN).unwrap();
        writer.bytes(&original.session).unwrap();
        writer.u64(original.used).unwrap();
        writer.u64(1).unwrap();
        let attempt = &original.attempts[0];
        write_occurrence(
            &mut writer,
            &original.paths,
            &attempt.occurrence,
            limits().budget,
        )
        .unwrap();
        // Changed by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution): version 1 has
        // no mask. It was:
        // write_observation(&mut writer, &attempt.observation).unwrap();
        write_observation(&mut writer, &attempt.observation, false).expect("encode observation");
        writer.u8(u8::from(attempt.granted)).unwrap();
        writer.u64(1).unwrap();
        let retry = &original.retries[0];
        write_occurrence(
            &mut writer,
            &original.paths,
            &retry.occurrence,
            limits().budget,
        )
        .unwrap();
        // Changed by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution). It was:
        // write_observation(&mut writer, &retry.observation).unwrap();
        write_observation(&mut writer, &retry.observation, false).expect("encode observation");
        writer.u64(retry.accepted_attempt as u64).unwrap();
        writer.u64(retry.fresh_before as u64).unwrap();
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the decoder refuses budget
        // recordings of version 1 (D5).
        // let decoded = decode_native_budget_recording(&writer.finish(), limits()).unwrap();
        // assert_eq!(decoded.session, original.session);
        // assert_eq!(decoded.used, original.used);
        // assert_eq!(decoded.attempts.as_ref(), original.attempts.as_ref());
        // assert_eq!(
        //     decoded.retries[0].occurrence,
        //     original.retries[0].occurrence
        // );
        // assert_eq!(
        //     decoded.retries[0].observation,
        //     original.retries[0].observation
        // );
        // assert_eq!(decoded.paths, original.paths);
        assert!(decode_native_budget_recording(&writer.finish(), limits()).is_err());

        let mut writer = Writer {
            wire: PhloWireEncoder::new(limits().wire),
        };
        writer.u64(0).unwrap();
        writer.u64(1).unwrap();
        writer.u64(7).unwrap();
        writer.u64(8).unwrap();
        let bytes = writer.finish();
        let mut reader = Reader::new(&bytes, limits().wire).unwrap();
        let mut paths = NativePathTrie::new(limits().budget.path_segments);
        let previous = paths.intern(PathId::ROOT, &[(7, 8)]).unwrap();
        assert!(read_path_delta(
            &mut reader,
            &mut paths,
            previous,
            limits().budget.path_segments,
            limits().total_path_segments,
        )
        .is_err());
    }

    #[test]
    fn historical_operation_journal_decodes() {
        let mut recording = recording();
        let rows = journal(&recording);
        let row = &rows[0];
        let mut writer = Writer {
            wire: PhloWireEncoder::new(limits().wire),
        };
        writer.bytes(JOURNAL_DOMAIN).unwrap();
        writer.u64(1).unwrap();
        writer.bytes(&row.occurrence.session).unwrap();
        write_path(
            &mut writer,
            &recording.paths.segments(row.occurrence.path),
            limits().budget.path_segments,
        )
        .unwrap();
        writer.u8(0).unwrap();
        let NativeOperationSource::Produce(source) = &row.source else {
            unreachable!()
        };
        write_produce(&mut writer, source).unwrap();
        writer.u8(0).unwrap();
        writer.u64(1).unwrap();
        writer.bytes(&row.footprint[0]).unwrap();
        writer.u64(0).unwrap();
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the link is optional (F7). It was:
        // write_link(&mut writer, row.introduction).unwrap();
        write_link(
            &mut writer,
            row.introduction
                .expect("a version 1 row has an introduction"),
        )
        .expect("link");
        writer.u8(0).unwrap();
        writer.u8(completion_tag(row.completion)).unwrap();
        writer.u64(row.budget_start as u64).unwrap();
        writer.u64(row.budget_end as u64).unwrap();
        let decoded =
            decode_native_operation_journal(&writer.finish(), &mut recording, limits()).unwrap();
        assert_eq!(decoded.as_ref(), &rows[..1]);
    }

    #[test]
    fn malformed_or_over_limit_records_fail_before_publication() {
        let original = recording();
        let bytes = encode_native_budget_recording(&original, limits()).unwrap();
        let mut trailing = bytes.clone();
        trailing.push(0);
        assert!(decode_native_budget_recording(&trailing, limits()).is_err());
        let mut short = limits();
        short.wire.total_bytes = bytes.len() - 1;
        assert!(decode_native_budget_recording(&bytes, short).is_err());
        let mut short = limits();
        short.budget.attempts = 1;
        assert!(decode_native_budget_recording(&bytes, short).is_err());
        let rows = journal(&original);
        let bytes = encode_native_operation_journal(&rows, &original.paths, limits()).unwrap();
        let mut short = limits();
        short.footprint_bytes = 1;
        assert!(decode_native_operation_journal(&bytes, &mut recording(), short).is_err());
    }

    /// C7b (DR-86): the Σ s_i limit is checked from the wire header before
    /// any node is allocated, and it counts a recording and its journal
    /// together.
    #[test]
    fn delta_limit_checked_before_allocation() {
        let mut writer = Writer {
            wire: PhloWireEncoder::new(limits().wire),
        };
        writer.u64(0).unwrap();
        writer.u64(3).unwrap();
        for segment in 0..3 {
            writer.u64(segment).unwrap();
            writer.u64(0).unwrap();
        }
        let bytes = writer.finish();
        for total in [0, 1, 2] {
            let mut paths = NativePathTrie::new(4);
            let mut reader = Reader::new(&bytes, limits().wire).unwrap();
            assert!(read_path_delta(&mut reader, &mut paths, PathId::ROOT, 4, total).is_err());
            assert_eq!(paths.node_count(), 0);
            let mut reader = Reader::new(&bytes[8..], limits().wire).unwrap();
            assert!(read_path(&mut reader, &mut paths, 4, total).is_err());
            assert_eq!(paths.node_count(), 0);
        }
        let mut paths = NativePathTrie::new(4);
        let mut reader = Reader::new(&bytes, limits().wire).unwrap();
        let node = read_path_delta(&mut reader, &mut paths, PathId::ROOT, 4, 3).unwrap();
        assert_eq!(paths.segments(node), vec![(0, 0), (1, 0), (2, 0)]);

        let original = recording();
        let recording_bytes = encode_native_budget_recording(&original, limits()).unwrap();
        let journal_bytes =
            encode_native_operation_journal(&journal(&original), &original.paths, limits())
                .unwrap();
        let mut tight = limits();
        tight.total_path_segments = 2;
        let mut decoded = decode_native_budget_recording(&recording_bytes, tight).unwrap();
        assert!(decode_native_operation_journal(&journal_bytes, &mut decoded, tight).is_err());
        tight.total_path_segments = 4;
        let mut decoded = decode_native_budget_recording(&recording_bytes, tight).unwrap();
        assert!(decode_native_operation_journal(&journal_bytes, &mut decoded, tight).is_ok());
    }

    fn shared_prefix(path: &[(u64, u64)], previous: &[(u64, u64)]) -> usize {
        path.iter()
            .zip(previous)
            .take_while(|(left, right)| left == right)
            .count()
    }

    fn path_chain() -> impl proptest::strategy::Strategy<Value = Vec<Vec<(u64, u64)>>> {
        proptest::collection::vec(proptest::collection::vec((0u64..3, 0u64..3), 0..7), 0..8)
    }

    /// Encodes `paths` as one delta chain with the segment encoder.
    fn segment_chain_bytes(paths: &[Vec<(u64, u64)>], maximum: usize) -> Vec<u8> {
        let mut writer = Writer {
            wire: PhloWireEncoder::new(limits().wire),
        };
        let mut previous: &[(u64, u64)] = &[];
        for path in paths {
            write_path_delta_segments(&mut writer, path, previous, maximum)
                .expect("bounded path encodes");
            previous = path;
        }
        writer.finish()
    }

    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(512))]

        /// Extracted from `NativePathDeltaCodec.v`: `delta_codec_round_trip`,
        /// `delta_codec_canonical`, and `delta_encoding_unique`. A random path chain
        /// round-trips exactly, consumes all bytes, and every non-maximal prefix
        /// encoding of every path is rejected.
        #[test]
        fn path_delta_chain_round_trips_and_rejects_every_noncanonical_prefix(
            paths in path_chain(),
        ) {
            let maximum = 6;
            let bytes = segment_chain_bytes(&paths, maximum);
            let mut reader = Reader::new(&bytes, limits().wire).expect("reader opens");
            let mut trie = NativePathTrie::new(maximum);
            let mut ids = Vec::new();
            let mut decoded_previous = PathId::ROOT;
            for path in &paths {
                let decoded = read_path_delta(&mut reader, &mut trie, decoded_previous, maximum, usize::MAX)
                    .expect("canonical encoding decodes");
                proptest::prop_assert_eq!(&trie.segments(decoded), path);
                ids.push(decoded);
                decoded_previous = decoded;
            }
            proptest::prop_assert!(reader.finish().is_ok());

            let mut previous: Vec<(u64, u64)> = Vec::new();
            let mut previous_id = PathId::ROOT;
            for (path, id) in paths.iter().zip(&ids) {
                for prefix in 0..shared_prefix(path, &previous) {
                    let mut writer = Writer {
                        wire: PhloWireEncoder::new(limits().wire),
                    };
                    writer.u64(prefix as u64).expect("prefix encodes");
                    writer.u64((path.len() - prefix) as u64).expect("length encodes");
                    for &(left, right) in &path[prefix..] {
                        writer.u64(left).expect("segment encodes");
                        writer.u64(right).expect("segment encodes");
                    }
                    let bytes = writer.finish();
                    let mut reader = Reader::new(&bytes, limits().wire)
                        .expect("reader opens");
                    let mut attempt = trie.clone();
                    proptest::prop_assert!(
                        read_path_delta(&mut reader, &mut attempt, previous_id, maximum, usize::MAX).is_err(),
                        "non-maximal prefix {} accepted for {:?} after {:?}",
                        prefix,
                        path,
                        previous
                    );
                }
                previous = path.clone();
                previous_id = *id;
            }
        }

        /// C7b (DR-86; `NativePathTrie.trie_decode_denotes_paths`): the trie
        /// encoder writes the bytes of the segment encoder. The v2 decoder and
        /// the v1 decoder both rebuild the encoder's trie with the same ids,
        /// for a recording chain followed by a journal chain that restarts at
        /// the empty path, and re-encoding the decoded ids gives the same
        /// bytes.
        #[test]
        fn trie_decode_round_trips_v1_v2(
            recording_paths in path_chain(),
            journal_paths in path_chain(),
        ) {
            let maximum = 6;
            let mut trie = NativePathTrie::new(maximum);
            let mut chains = Vec::new();
            for chain in [&recording_paths, &journal_paths] {
                let mut previous: (&[(u64, u64)], PathId) = (&[], PathId::ROOT);
                let mut ids = Vec::new();
                for path in chain.iter() {
                    let id = trie.intern_delta(path, previous.0, previous.1).expect("path fits");
                    ids.push(id);
                    previous = (path, id);
                }
                chains.push(ids);
            }
            let mut v2 = Vec::new();
            for (ids, paths) in chains.iter().zip([&recording_paths, &journal_paths]) {
                let mut writer = Writer {
                    wire: PhloWireEncoder::new(limits().wire),
                };
                let mut previous = PathId::ROOT;
                for id in ids {
                    write_path_delta(&mut writer, &trie, *id, previous, maximum).expect("path encodes");
                    previous = *id;
                }
                let bytes = writer.finish();
                proptest::prop_assert_eq!(&bytes, &segment_chain_bytes(paths, maximum));
                v2.push(bytes);
            }

            let mut decoded = NativePathTrie::new(maximum);
            for (bytes, ids) in v2.iter().zip(&chains) {
                let mut reader = Reader::new(bytes, limits().wire).expect("reader opens");
                let mut previous = PathId::ROOT;
                for id in ids {
                    let node = read_path_delta(&mut reader, &mut decoded, previous, maximum, usize::MAX)
                        .expect("canonical encoding decodes");
                    proptest::prop_assert_eq!(node, *id);
                    previous = node;
                }
                proptest::prop_assert!(reader.finish().is_ok());
            }
            proptest::prop_assert_eq!(&decoded, &trie);

            let mut historical = NativePathTrie::new(maximum);
            for (chain, ids) in [&recording_paths, &journal_paths].into_iter().zip(&chains) {
                let mut writer = Writer {
                    wire: PhloWireEncoder::new(limits().wire),
                };
                for path in chain.iter() {
                    write_path(&mut writer, path, maximum).expect("path encodes");
                }
                let bytes = writer.finish();
                let mut reader = Reader::new(&bytes, limits().wire).expect("reader opens");
                for id in ids {
                    let node = read_path(&mut reader, &mut historical, maximum, usize::MAX)
                        .expect("historical path decodes");
                    proptest::prop_assert_eq!(node, *id);
                }
            }
            proptest::prop_assert_eq!(&historical, &trie);
        }
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5; recording format F6):
    /// the journal with one native-store row: a produce source, an introduction link, no COMM
    /// and no refusals.
    fn native_store_journal(recording: &NativeBudgetRecording) -> Vec<NativeOperationRecord> {
        let mut row = journal(recording)[0].clone();
        row.completion = RSpaceOperationCompletion::NativeStored;
        vec![row]
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5; recording format F6):
    /// the encoded journal of `rows` under the domain `domain`, which has the length of the
    /// version 4 domain.
    fn journal_bytes_as(
        rows: Vec<NativeOperationRecord>,
        recording: &NativeBudgetRecording,
        domain: &[u8],
    ) -> Vec<u8> {
        let rows: Arc<[NativeOperationRecord]> = rows.into();
        let mut bytes = encode_native_operation_journal(&rows, &recording.paths, limits())
            .expect("the journal encodes");
        assert_eq!(domain.len(), JOURNAL_DOMAIN_V4.len());
        let start = bytes
            .windows(JOURNAL_DOMAIN_V4.len())
            .position(|window| window == JOURNAL_DOMAIN_V4)
            .expect("the journal names version 4");
        bytes[start..start + domain.len()].copy_from_slice(domain);
        bytes
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5; recording format F6):
    /// version 4 carries a native-store row as the completion tag 3, and the row round-trips to
    /// the same bytes.
    #[test]
    fn v4_journal_round_trips_a_native_store_row() {
        let mut recording = recording();
        let rows: Arc<[NativeOperationRecord]> = native_store_journal(&recording).into();
        let bytes = encode_native_operation_journal(&rows, &recording.paths, limits())
            .expect("the journal encodes");
        assert!(bytes
            .windows(JOURNAL_DOMAIN_V4.len())
            .any(|window| window == JOURNAL_DOMAIN_V4));
        let decoded = decode_native_operation_journal(&bytes, &mut recording, limits())
            .expect("version 4 decodes");
        assert_eq!(decoded.as_ref(), rows.as_ref());
        assert_eq!(
            encode_native_operation_journal(&decoded, &recording.paths, limits())
                .expect("the journal encodes"),
            bytes
        );
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5; recording format F6):
    /// version 3 has no completion tag 3. The same bytes under the version 3 domain are rejected,
    /// while a `Stored` row under that domain still decodes, because the layouts are equal.
    #[test]
    fn v3_journal_rejects_the_native_stored_tag() {
        let original = recording();
        let stored = journal(&original)[..1].to_vec();
        let bytes = journal_bytes_as(stored.clone(), &original, JOURNAL_DOMAIN_V3);
        let decoded = decode_native_operation_journal(&bytes, &mut recording(), limits())
            .expect("a version 3 stored row decodes");
        assert_eq!(decoded.as_ref(), stored.as_slice());
        let bytes = journal_bytes_as(
            native_store_journal(&original),
            &original,
            JOURNAL_DOMAIN_V3,
        );
        assert!(decode_native_operation_journal(&bytes, &mut recording(), limits()).is_err());
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5; recording format F6):
    /// a native-store row with a COMM, with refusals or with a consume source is malformed in
    /// version 4.
    #[test]
    fn v4_journal_rejects_a_native_store_row_with_a_comm_refusals_or_a_consume() {
        let original = recording();
        let fixture = journal(&original);
        let mut with_comm = fixture[1].clone();
        with_comm.completion = RSpaceOperationCompletion::NativeStored;
        let mut with_refusals = native_store_journal(&original);
        let NativeOperationSource::Produce(produce) = &fixture[0].source else {
            panic!("the first fixture row has a produce source");
        };
        with_refusals[0].refusals = vec![NativeRefusal {
            source: Arc::new(NativeCommSource {
                consume: NativeConsumeSource {
                    channels: vec![produce.channel].into(),
                    hash: [8; 32],
                    persistent: false,
                },
                produces: vec![produce.clone()].into(),
                peeks: Arc::from([]),
                repetitions: Arc::from([]),
            }),
            position: 1,
        }]
        .into();
        let mut consume = native_store_journal(&original);
        consume[0].source = fixture[1].source.clone();
        for rows in [vec![fixture[0].clone(), with_comm], with_refusals, consume] {
            let rows: Arc<[NativeOperationRecord]> = rows.into();
            let bytes = encode_native_operation_journal(&rows, &original.paths, limits())
                .expect("the encoder writes the rows as given");
            assert!(decode_native_operation_journal(&bytes, &mut recording(), limits()).is_err());
        }
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): version 5 keeps
    /// each refused event (tags 0-3) through the wire.
    #[test]
    fn budget_v5_round_trips_every_refused_event() {
        for limit in [
            None,
            Some(RefusedEvent::Start { source: [9; 32] }),
            Some(RefusedEvent::Attempt {
                row: 3,
                stage: NativeAttemptStage::Comm,
            }),
            Some(RefusedEvent::Attempt {
                row: 0,
                stage: NativeAttemptStage::ConsumeIntroduction,
            }),
            Some(RefusedEvent::Refusal { row: 7 }),
            Some(RefusedEvent::CommSource { row: 1 }),
        ] {
            let mut original = recording();
            original.limit = limit;
            let bytes = encode_native_budget_recording(&original, limits()).expect("v5 encodes");
            let decoded = decode_native_budget_recording(&bytes, limits()).expect("v5 decodes");
            assert_eq!(decoded.limit, limit);
        }
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the withdrawn tags
    /// 4 (owner table) and 5 (firing), an unknown tag, a presence byte other than 0 and 1, and a
    /// row at the operation limit are malformed.
    #[test]
    fn budget_decoder_rejects_refused_event_tags_4_and_5() {
        let mut original = recording();
        original.limit = Some(RefusedEvent::Refusal { row: 2 });
        let bytes = encode_native_budget_recording(&original, limits()).expect("v5 encodes");
        let tag_at = bytes.len() - 9;
        assert_eq!(bytes[tag_at], 2);
        for tag in [4_u8, 5, 6, 255] {
            let mut forged = bytes.clone();
            forged[tag_at] = tag;
            assert!(decode_native_budget_recording(&forged, limits()).is_err());
        }
        let mut presence = bytes.clone();
        presence[tag_at - 1] = 2;
        assert!(decode_native_budget_recording(&presence, limits()).is_err());
        original.limit = Some(RefusedEvent::CommSource {
            row: limits().operations,
        });
        let bytes = encode_native_budget_recording(&original, limits()).expect("v5 encodes");
        assert!(decode_native_budget_recording(&bytes, limits()).is_err());
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): a version 4
    /// recording has no refused event, so its bytes are the version 5 bytes without the final
    /// presence byte.
    /// Changed by the ca-canary merge of 2026-11-25 (DR-140; step 6; S2 (b), point 5): version 5
    /// also carries the step-6 fields of each attempt, so the version 4 bytes come from
    /// `budget_v4_bytes`.
    #[test]
    fn budget_v4_decodes_with_no_refused_event() {
        let original = recording();
        // Changed by the ca-canary merge of 2026-11-25 (DR-140; step 6; S2 (b), point 5). It was:
        // let current = encode_native_budget_recording(&original, limits()).expect("v5 encodes");
        // let at = current
        //     .windows(BUDGET_DOMAIN_V5.len())
        //     .position(|window| window == BUDGET_DOMAIN_V5)
        //     .expect("the v5 domain opens the recording");
        // let mut v4 = current[..current.len() - 1].to_vec();
        // v4[at..at + BUDGET_DOMAIN_V4.len()].copy_from_slice(BUDGET_DOMAIN_V4);
        let v4 = budget_v4_bytes(&original);
        let decoded = decode_native_budget_recording(&v4, limits()).expect("v4 decodes");
        assert_eq!(decoded.limit, None);
        assert_eq!(decoded.attempts, original.attempts);
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording format
    /// F7): decodes `rows` against a fresh copy of `recording`, through the wire (budget version
    /// 5, journal version 4).
    fn decode_rows(
        recording: &NativeBudgetRecording,
        rows: &[NativeOperationRecord],
    ) -> Result<Arc<[NativeOperationRecord]>, InterpreterError> {
        let bytes = encode_native_budget_recording(recording, limits()).expect("v5 encodes");
        let mut decoded = decode_native_budget_recording(&bytes, limits()).expect("v5 decodes");
        let journal = encode_native_operation_journal(rows, &recording.paths, limits())
            .expect("the encoder writes the rows as given");
        decode_native_operation_journal(&journal, &mut decoded, limits())
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording format
    /// F7): the fixture rows truncated by a limit: the produce row with an absent introduction
    /// (the first truncated state) and the consume row with a source-only COMM (the third).
    fn truncated_rows(recording: &NativeBudgetRecording) -> Vec<NativeOperationRecord> {
        let mut rows = journal(recording).to_vec();
        rows[0].introduction = None;
        rows[0].completion = RSpaceOperationCompletion::Rejected;
        rows[1]
            .comm
            .as_mut()
            .expect("the second fixture row has a COMM")
            .observation = None;
        rows[1].completion = RSpaceOperationCompletion::Rejected;
        rows
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording format
    /// F7): a refusal of the fixture's COMM source.
    fn fixture_refusal(rows: &[NativeOperationRecord]) -> NativeRefusal {
        NativeRefusal {
            source: Arc::clone(
                &rows[1]
                    .comm
                    .as_ref()
                    .expect("the second row has a COMM")
                    .source,
            ),
            position: 0,
        }
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording format
    /// F7): lane K 6.1 `TruncatedRowsEncodable`: version 4 encodes an absent introduction
    /// (tag 2) and a source-only COMM (tag 2), and a recording that names a refused event decodes
    /// them to the same rows.
    #[test]
    fn v4_journal_round_trips_rows_truncated_by_the_limit() {
        let mut original = recording();
        original.limit = Some(RefusedEvent::Attempt {
            row: 1,
            stage: NativeAttemptStage::Comm,
        });
        let rows = truncated_rows(&original);
        let decoded = decode_rows(&original, &rows).expect("truncated rows decode under a limit");
        assert_eq!(decoded.as_ref(), rows.as_slice());
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording format
    /// F7): lane K 6.1 `ForgedLimitRejected` at the decoder: without a refused event, an absent
    /// introduction is malformed.
    #[test]
    fn v4_journal_rejects_an_absent_introduction_without_a_limit() {
        let original = recording();
        let mut rows = journal(&original).to_vec();
        rows[0] = truncated_rows(&original)[0].clone();
        assert!(decode_rows(&original, &rows).is_err());
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording format
    /// F7): lane K 6.1 `ForgedLimitRejected` at the decoder: without a refused event, a
    /// source-only COMM is malformed.
    #[test]
    fn v4_journal_rejects_a_source_only_comm_without_a_limit() {
        let original = recording();
        let mut rows = journal(&original).to_vec();
        rows[1] = truncated_rows(&original)[1].clone();
        assert!(decode_rows(&original, &rows).is_err());
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording format
    /// F7): an absent introduction needs the completion `Rejected` and no COMM, also under a
    /// limit.
    #[test]
    fn v4_journal_rejects_an_absent_introduction_on_a_stored_row() {
        let mut original = recording();
        original.limit = Some(RefusedEvent::CommSource { row: 0 });
        let rows = journal(&original).to_vec();
        let mut absent_stored = rows.clone();
        absent_stored[0].introduction = None;
        assert!(decode_rows(&original, &absent_stored).is_err());
        let mut absent_with_comm = rows;
        absent_with_comm[1].introduction = None;
        absent_with_comm[1].completion = RSpaceOperationCompletion::Rejected;
        assert!(decode_rows(&original, &absent_with_comm).is_err());
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording format
    /// F7): lane K 6.1 control `V3EncodingUnsafe` (Rocq `nc_v3_cannot_encode_a_truncated_row`):
    /// version 3 has no introduction tag 2 and no COMM tag 2, so the same truncated rows under the
    /// version 3 domain are malformed, while version 4 decodes them.
    #[test]
    fn v3_journal_rejects_v4_tags() {
        let mut original = recording();
        original.limit = Some(RefusedEvent::Attempt {
            row: 1,
            stage: NativeAttemptStage::Comm,
        });
        let truncated = truncated_rows(&original);
        for row in 0..truncated.len() {
            let mut rows = journal(&original).to_vec();
            rows[row] = truncated[row].clone();
            let v3 = journal_bytes_as(rows.clone(), &original, JOURNAL_DOMAIN_V3);
            let mut decoded = recording();
            decoded.limit = original.limit;
            assert!(decode_native_operation_journal(&v3, &mut decoded, limits()).is_err());
            let v4 = journal_bytes_as(rows.clone(), &original, JOURNAL_DOMAIN_V4);
            let mut decoded = recording();
            decoded.limit = original.limit;
            let rows_v4 = decode_native_operation_journal(&v4, &mut decoded, limits())
                .expect("version 4 decodes the truncated row");
            assert_eq!(rows_v4.as_ref(), rows.as_slice());
        }
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording format
    /// F7, version pairing): a version 5 recording pairs only with a version 4 journal, while a
    /// version 4 recording still decodes a version 3 journal.
    #[test]
    fn v5_budget_rejects_a_v3_journal() {
        let original = recording();
        let rows = journal(&original)[..1].to_vec();
        let v3 = journal_bytes_as(rows.clone(), &original, JOURNAL_DOMAIN_V3);
        let bytes = encode_native_budget_recording(&original, limits()).expect("v5 encodes");
        let mut v5 = decode_native_budget_recording(&bytes, limits()).expect("v5 decodes");
        assert!(v5.budget_v5);
        assert!(decode_native_operation_journal(&v3, &mut v5, limits()).is_err());
        let v4 = journal_bytes_as(rows.clone(), &original, JOURNAL_DOMAIN_V4);
        let decoded = decode_native_operation_journal(&v4, &mut v5, limits())
            .expect("a version 5 recording decodes a version 4 journal");
        assert_eq!(decoded.as_ref(), rows.as_slice());
        let mut v4_recording = recording();
        assert!(!v4_recording.budget_v5);
        let decoded = decode_native_operation_journal(&v3, &mut v4_recording, limits())
            .expect("a version 4 recording decodes a version 3 journal");
        assert_eq!(decoded.as_ref(), rows.as_slice());
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording format
    /// F7, L1): lane K 6.1 control `TruncatedRefusalsRejectedUnsafe`: a produce row that a limit
    /// stopped after recorded refusals decodes under the limit.
    #[test]
    fn produce_rejected_row_with_refusals_is_accepted_under_a_limit() {
        let mut original = recording();
        original.limit = Some(RefusedEvent::CommSource { row: 0 });
        let mut rows = journal(&original).to_vec();
        rows[0].completion = RSpaceOperationCompletion::Rejected;
        rows[0].refusals = vec![fixture_refusal(&rows)].into();
        let decoded = decode_rows(&original, &rows).expect("the produce row decodes");
        assert_eq!(decoded.as_ref(), rows.as_slice());
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording format
    /// F7): without a refused event, a `Rejected` row with refusals is malformed.
    #[test]
    fn truncated_row_with_refusals_rejected_without_a_limit() {
        let original = recording();
        let mut rows = journal(&original).to_vec();
        rows[0].completion = RSpaceOperationCompletion::Rejected;
        rows[0].refusals = vec![fixture_refusal(&rows)].into();
        assert!(decode_rows(&original, &rows).is_err());
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording format
    /// F7, L1): lane K 6.1 control `ConsumeRejectedRefusalsUnsafe` (Rocq
    /// `consume_truncations_carry_no_refusals` and `nc_consume_rejected_refusals_widen_forgery`):
    /// a consume tries one tuple, so a `Rejected` consume row with refusals is malformed, also
    /// under a limit.
    #[test]
    fn consume_rejected_row_with_refusals_is_rejected() {
        let mut original = recording();
        original.limit = Some(RefusedEvent::CommSource { row: 1 });
        let mut rows = journal(&original).to_vec();
        let refusal = fixture_refusal(&rows);
        rows[1].comm = None;
        rows[1].completion = RSpaceOperationCompletion::Rejected;
        rows[1].refusals = vec![refusal].into();
        assert!(decode_rows(&original, &rows).is_err());
    }

    /// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution; decision 6): the
    /// recording of `recording` whose one attempt is a COMM over two regions with the data-only
    /// mask `mask`, and which has no retry.
    fn masked_recording(mask: Vec<u8>) -> NativeBudgetRecording {
        let region = |identity: u8| models::rhoapi::CostRegion {
            instance_id: vec![identity; 32],
            signature: Some(CostSignature {
                value: Some(models::rhoapi::cost_signature::Value::Ground(vec![
                    identity,
                ])),
            }),
            price: U256::ZERO.to_be_bytes().to_vec(),
            ..Default::default()
        };
        let mut original = recording();
        let mut observation = original.attempts[0].observation.as_ref().clone();
        observation.kind = AuthorityByteEventKind::Comm;
        observation.authority = CostAuthority {
            regions: vec![region(1), region(2)],
        };
        observation.data_only = mask;
        let mut attempts = original.attempts.to_vec();
        attempts[0].occurrence.stage = NativeAttemptStage::Comm;
        attempts[0].observation = Arc::new(observation);
        original.attempts = attempts.into();
        original.retries = Arc::from([]);
        original
    }

    /// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution; decision 6): a
    /// COMM row of budget V5 carries its data-only mask through the wire, and the encoding is
    /// canonical. A version 4 recording has no mask, so its COMM rows decode with an empty mask.
    /// It binds the premise of the attribution models that replay reads the mask that play wrote.
    #[test]
    fn a_masked_comm_row_round_trips_and_version_4_decodes_an_empty_mask() {
        for mask in [vec![0b01], vec![0b10], Vec::new()] {
            let original = masked_recording(mask.clone());
            let bytes = encode_native_budget_recording(&original, limits()).expect("v5 encodes");
            let decoded = decode_native_budget_recording(&bytes, limits()).expect("v5 decodes");
            assert_eq!(decoded.attempts.as_ref(), original.attempts.as_ref());
            assert_eq!(decoded.attempts[0].observation.data_only, mask);
            assert_eq!(
                encode_native_budget_recording(&decoded, limits()).expect("v5 encodes"),
                bytes
            );
        }
        let unmasked = masked_recording(Vec::new());
        let decoded = decode_native_budget_recording(&budget_v4_bytes(&unmasked), limits())
            .expect("v4 decodes");
        assert_eq!(decoded.attempts.as_ref(), unmasked.attempts.as_ref());
        assert!(decoded.attempts[0].observation.data_only.is_empty());
    }

    /// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution; decision 6): a
    /// mask that is not canonical is malformed, in the encoder and in the decoder. Over two regions
    /// the canonical masks are 0b01 and 0b10: a mask with no set bit, with no clear bit, with a set
    /// padding bit or with another length is refused, and so is a mask on a row that is not a
    /// COMM. The decoder reads the forged bytes of an encoded recording, whose mask byte is the one
    /// byte where the encodings of the masks 0b01 and 0b10 differ. It binds the premise of the
    /// attribution models that replay reads the mask that play wrote.
    #[test]
    fn a_non_canonical_mask_is_malformed() {
        for mask in [vec![0b00], vec![0b11], vec![0b101], vec![0b01, 0], vec![
            0b1000_0001,
        ]] {
            assert!(
                encode_native_budget_recording(&masked_recording(mask.clone()), limits()).is_err(),
                "{mask:?}"
            );
        }
        let mut introduction = recording();
        let mut attempts = introduction.attempts.to_vec();
        let mut observation = attempts[0].observation.as_ref().clone();
        observation.data_only = vec![0b01];
        attempts[0].observation = Arc::new(observation);
        introduction.attempts = attempts.into();
        introduction.retries = Arc::from([]);
        assert!(encode_native_budget_recording(&introduction, limits()).is_err());

        let low = encode_native_budget_recording(&masked_recording(vec![0b01]), limits())
            .expect("v5 encodes");
        let high = encode_native_budget_recording(&masked_recording(vec![0b10]), limits())
            .expect("v5 encodes");
        assert_eq!(low.len(), high.len());
        let differing: Vec<usize> = (0..low.len()).filter(|at| low[*at] != high[*at]).collect();
        assert_eq!(
            differing.len(),
            1,
            "the encodings differ only in the mask byte"
        );
        let at = differing[0];
        for forged_byte in [0b00_u8, 0b11, 0b101, 0b100] {
            let mut forged = low.clone();
            forged[at] = forged_byte;
            assert!(
                decode_native_budget_recording(&forged, limits()).is_err(),
                "{forged_byte:#b}"
            );
        }
    }

    /// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution; decision 6):
    /// `observation_bytes` counts each byte that `write_observation` writes (S5a). A COMM row of
    /// budget V5 adds the 8-byte length and the payload of its mask, also when the mask is empty,
    /// and a row of another kind, or a row of version 4, adds nothing. The attribution models do
    /// not model the wire, so this test binds that premise.
    #[test]
    fn observation_bytes_equals_the_encoded_length_with_a_mask() {
        let comm = masked_recording(vec![0b10]).attempts[0]
            .observation
            .as_ref()
            .clone();
        let unmasked_comm = ByteObservation {
            data_only: Vec::new(),
            ..comm.clone()
        };
        let introduction = recording().attempts[0].observation.as_ref().clone();
        let legacy = ByteObservation {
            measurement: None,
            legacy_amount: Some(9),
            ..unmasked_comm.clone()
        };
        for (observation, masked) in [
            (&comm, true),
            (&unmasked_comm, true),
            (&unmasked_comm, false),
            (&introduction, true),
            (&introduction, false),
            (&legacy, true),
            (&legacy, false),
        ] {
            let mut wire = Writer {
                wire: PhloWireEncoder::new(limits().wire),
            };
            write_observation(&mut wire, observation, masked).expect("the observation encodes");
            let encoded = u64::try_from(wire.finish().len()).expect("a small encoding");
            assert_eq!(
                encoded,
                super::super::evidence::observation_bytes(observation, masked),
                "{:?} masked {masked}",
                observation.kind
            );
        }
        let mut wire = Writer {
            wire: PhloWireEncoder::new(limits().wire),
        };
        assert!(write_observation(&mut wire, &comm, false).is_err());
    }
}
