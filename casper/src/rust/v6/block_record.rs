use models::casper::{EventProto, ProcessedSystemDeployProto};
use models::rust::block_hash::BlockHash;
use models::rust::casper::protocol::casper_message::{Event, ProcessedSystemDeploy};
use models::rust::deploy_id::DeployIdV6;
use prost::bytes::Bytes;
use prost::Message;
// Added by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5): the recorded bound
// source of a run (S5).
use rholang::rust::interpreter::accounting::native_phlo_rules::NativeBoundSource;
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5, part 3a): the close order of
// block tag 23 and its decoder (recording format revision 2, section 2).
use rholang::rust::interpreter::accounting::rev_stack::{CloseChannelOrder, CloseTurns};

use super::body::StateHash;
use super::footprint::{Footprint, FootprintCellProto};
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4): a record key decodes as a
// DeployIdV6.
// use super::gate::{GateEntry, GateEntryProto};
use super::gate::{deploy_id_from_bytes, GateEntry, GateEntryProto};
// Added by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5): the evidence of a
// metered run (S5).
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5, part 3a): the close firings
// of block tag 22 are `FiringUsage` entries. It was:
// use super::meter::NativeEvidence;
use super::meter::{FiringUsage, NativeEvidence};
use super::record::{ExecutionRecord, VoidReason};
use super::settle::{Settlement, SettlementProto};
// Retired by the ca-canary merge of 2026-11-28 (D.4, approval A4 row G5): the commented import of
// Greg's surface metering (`SurfaceCellsProto`, `Surfaces`), which is not adopted. Restore:
// sed -n '28,30p' ~/.claude/plans/ca-merge-d4-pre-apply/casper__src__rust__v6__block_record.rs

#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RecordEntryProto {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4): tag 1 holds the 32-byte
    // DeployIdV6 of the envelope.
    #[prost(bytes = "bytes", tag = "1")]
    pub envelope_id: Bytes,
    #[prost(uint32, tag = "5")]
    pub outcome: u32,
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 6, DR-131): only COMMs
    // and stored bytes are metered, so the compute phlo leaves the record. Tag 6 is reserved,
    // and the stored-byte phlo takes tag 20.
    // #[prost(uint64, tag = "6")]
    // pub compute_phlo: u64,
    #[prost(message, repeated, tag = "13")]
    pub user_log: Vec<EventProto>,
    #[prost(uint64, tag = "16")]
    pub comm_phlo: u64,
    #[prost(message, repeated, tag = "17")]
    pub footprint: Vec<FootprintCellProto>,
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 6): Greg's surface
    // metering is not adopted. Tags 18 and 19 are reserved.
    // #[prost(message, repeated, tag = "18")]
    // pub surfaces: Vec<SurfaceCellsProto>,
    // #[prost(message, repeated, tag = "19")]
    // pub work: Vec<SurfaceCellsProto>,
    // Added by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 6, DR-131): the
    // stored-byte phlo of the run.
    #[prost(uint64, tag = "20")]
    pub byte_phlo: u64,
    // Added by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5): the evidence of
    // the run, which replay checks (S5): its encoded budget recording, its encoded operation
    // journal, and its bound source (0 SignedLimit, 1 Certificate).
    #[prost(bytes = "bytes", tag = "21")]
    pub native_recording: Bytes,
    #[prost(bytes = "bytes", tag = "22")]
    pub native_operations: Bytes,
    #[prost(uint32, tag = "23")]
    pub bound_source: u32,
}

#[derive(Clone, PartialEq, ::prost::Message)]
pub struct BlockRecordProto {
    #[prost(bytes = "bytes", tag = "1")]
    pub target: Bytes,
    #[prost(bytes = "bytes", tag = "2")]
    pub pre_root: Bytes,
    #[prost(bytes = "bytes", tag = "3")]
    pub mid_root: Bytes,
    #[prost(bytes = "bytes", tag = "4")]
    pub post_root: Bytes,
    #[prost(message, repeated, tag = "5")]
    pub entries: Vec<RecordEntryProto>,
    #[prost(message, repeated, tag = "6")]
    pub system_deploys: Vec<ProcessedSystemDeployProto>,
    #[prost(message, repeated, tag = "11")]
    pub gate: Vec<GateEntryProto>,
    #[prost(message, optional, tag = "12")]
    pub settlement: Option<SettlementProto>,
    #[prost(uint32, tag = "13")]
    pub void_reason: u32,
    #[prost(uint64, tag = "20")]
    pub close_phlo: u64,
    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5, part 3a): the firings of
    // the close (tag 22, `close_firings`) and the order of the close's journal-closed cell steps
    // (tag 23, `close_order`). A failed close keeps both. Tag 23 is bounded by bytes only: the
    // stream bound at receive (R3-9).
    #[prost(message, repeated, tag = "22")]
    pub close_firings: Vec<FiringUsageProto>,
    #[prost(message, repeated, tag = "23")]
    pub close_order: Vec<CloseChannelOrder>,
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5, part 3a): one firing of block
// tag 22 (step-5 design, item 11): the payer is the sorted list of 32-byte custody keys, `charged`
// is the usage within the bound, and `bound` when the firing is exhausted.
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct FiringUsageProto {
    #[prost(bytes = "bytes", tag = "1")]
    pub firing_id: Bytes,
    #[prost(bytes = "bytes", repeated, tag = "2")]
    pub payer: Vec<Bytes>,
    #[prost(uint64, tag = "3")]
    pub bound: u64,
    #[prost(uint64, tag = "4")]
    pub charged: u64,
    #[prost(bool, tag = "5")]
    pub exhausted: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnvelopeOutcome {
    NotRun,
    Completed,
    UserFailure,
    Exhausted,
    Conflicted,
    Overdrawn,
    Voided,
    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): a run that exceeded
    // its certified bound, which charges no one (S5; DR-113).
    CertificateOverrun,
    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 6; steps 5 and 6): a run whose
    // declared per-firing limit ran out (S5, section 5).
    FiringExhausted,
}

impl EnvelopeOutcome {
    pub fn tag(self) -> u32 {
        match self {
            EnvelopeOutcome::NotRun => 0,
            EnvelopeOutcome::Completed => 1,
            EnvelopeOutcome::UserFailure => 2,
            EnvelopeOutcome::Exhausted => 3,
            EnvelopeOutcome::Conflicted => 5,
            EnvelopeOutcome::Overdrawn => 6,
            EnvelopeOutcome::Voided => 7,
            // Added by the ca-canary merge of 2026-11-25 (DR-139 item 6; steps 5 and 6).
            EnvelopeOutcome::CertificateOverrun => 8,
            EnvelopeOutcome::FiringExhausted => 9,
        }
    }

    pub fn from_tag(tag: u32) -> Result<Self, String> {
        match tag {
            0 => Ok(EnvelopeOutcome::NotRun),
            1 => Ok(EnvelopeOutcome::Completed),
            2 => Ok(EnvelopeOutcome::UserFailure),
            3 => Ok(EnvelopeOutcome::Exhausted),
            5 => Ok(EnvelopeOutcome::Conflicted),
            6 => Ok(EnvelopeOutcome::Overdrawn),
            7 => Ok(EnvelopeOutcome::Voided),
            // Added by the ca-canary merge of 2026-11-25 (DR-139 item 6; steps 5 and 6).
            8 => Ok(EnvelopeOutcome::CertificateOverrun),
            9 => Ok(EnvelopeOutcome::FiringExhausted),
            other => Err(format!("unknown envelope outcome {other}")),
        }
    }
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5): the wire form of a
// recorded bound source (S5, tag 23).
fn bound_source_tag(source: NativeBoundSource) -> u32 {
    match source {
        NativeBoundSource::SignedLimit => 0,
        NativeBoundSource::Certificate => 1,
    }
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5).
fn bound_source_from_tag(tag: u32) -> Result<NativeBoundSource, String> {
    match tag {
        0 => Ok(NativeBoundSource::SignedLimit),
        1 => Ok(NativeBoundSource::Certificate),
        other => Err(format!("unknown bound source {other}")),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExecutedEnvelope {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4): the key is the envelope's
    // DeployIdV6.
    // pub envelope_id: Bytes,
    pub envelope_id: DeployIdV6,
    pub outcome: EnvelopeOutcome,
    pub comm_phlo: u64,
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 6, DR-131): the
    // stored-byte phlo replaces the compute phlo, and Greg's surface metering is not recorded.
    // pub compute_phlo: u64,
    pub byte_phlo: u64,
    pub user_log: Vec<Event>,
    pub footprint: Footprint,
    // Retired by the ca-canary merge of 2026-11-28 (D.4, approval A4 row G5): the commented fields
    // `surfaces` and `work` of a run's record: Greg's surface metering, which is not adopted.
    // Restore:
    // sed -n '203,204p' ~/.claude/plans/ca-merge-d4-pre-apply/casper__src__rust__v6__block_record.rs
    // Added by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5): the evidence of
    // the run (S5, tags 21-23). An envelope that did not run has empty evidence.
    pub evidence: NativeEvidence,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RecordEntry {
    pub executed: ExecutedEnvelope,
}

impl RecordEntry {
    pub fn check(&self) -> Result<(), String> {
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4): a DeployIdV6 always
        // names its envelope, and the decoder refuses a key that is not 32 bytes.
        // if self.executed.envelope_id.is_empty() {
        //     return Err("a record entry names its envelope".into());
        // }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct BlockRecord {
    target: BlockHash,
    pre_root: StateHash,
    mid_root: StateHash,
    post_root: StateHash,
    entries: Vec<RecordEntry>,
    system_deploys: Vec<ProcessedSystemDeploy>,
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4).
    // envelope_ids: Vec<Bytes>,
    envelope_ids: Vec<DeployIdV6>,
    gate: Vec<GateEntry>,
    settlement: Option<Settlement>,
    void_reason: Option<VoidReason>,
    close_phlo: u64,
    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5, part 3a): tags 22 and 23.
    close_firings: Vec<FiringUsage>,
    close_order: Vec<CloseChannelOrder>,
}

impl BlockRecord {
    pub fn voided(
        target: BlockHash,
        pre_root: StateHash,
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4).
        // envelope_ids: &[Bytes],
        envelope_ids: &[DeployIdV6],
        reason: VoidReason,
    ) -> Self {
        let entries = envelope_ids
            .iter()
            .map(|id| RecordEntry {
                executed: ExecutedEnvelope {
                    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3, 4 and 6).
                    // The replaced lines were `envelope_id: id.clone()`, `compute_phlo: 0`,
                    // `surfaces: Vec::new()` and `work: Vec::new()`.
                    envelope_id: *id,
                    outcome: EnvelopeOutcome::Voided,
                    comm_phlo: 0,
                    byte_phlo: 0,
                    user_log: Vec::new(),
                    footprint: Footprint::default(),
                    // Added by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5).
                    evidence: NativeEvidence::default(),
                },
            })
            .collect();
        let mut record = BlockRecord::new(
            target,
            pre_root.clone(),
            pre_root.clone(),
            pre_root,
            entries,
            Vec::new(),
        )
        .expect("void entries name their envelopes");
        record.void_reason = Some(reason);
        record
    }

    pub fn with_failed_close(mut self) -> Self {
        self.post_root = self.pre_root.clone();
        self.void_reason = Some(VoidReason::CloseFailed);
        self.close_phlo = 0;
        self
    }

    pub fn with_close_phlo(mut self, close_phlo: u64) -> Self {
        self.close_phlo = close_phlo;
        self
    }

    pub fn close_phlo(&self) -> u64 { self.close_phlo }

    #[cfg(test)]
    pub(crate) fn empty(target: BlockHash, pre_root: StateHash, post_root: StateHash) -> Self {
        Self::with_mid(target, pre_root.clone(), pre_root, post_root)
    }

    #[cfg(test)]
    pub(crate) fn with_mid(
        target: BlockHash,
        pre_root: StateHash,
        mid_root: StateHash,
        post_root: StateHash,
    ) -> Self {
        Self::new(
            target,
            pre_root,
            mid_root,
            post_root,
            Vec::new(),
            Vec::new(),
        )
        .expect("a record with no entries")
    }

    pub fn new(
        target: BlockHash,
        pre_root: StateHash,
        mid_root: StateHash,
        post_root: StateHash,
        entries: Vec<RecordEntry>,
        system_deploys: Vec<ProcessedSystemDeploy>,
    ) -> Result<Self, String> {
        entries.iter().try_for_each(RecordEntry::check)?;
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4). The replaced line was
        // `.map(|entry| entry.executed.envelope_id.clone())`.
        let envelope_ids = entries
            .iter()
            .map(|entry| entry.executed.envelope_id)
            .collect();
        Ok(BlockRecord {
            target,
            pre_root,
            mid_root,
            post_root,
            entries,
            system_deploys,
            envelope_ids,
            gate: Vec::new(),
            settlement: None,
            void_reason: None,
            close_phlo: 0,
            // Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5, part 3a).
            close_firings: Vec::new(),
            close_order: Vec::new(),
        })
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5, part 3a): the close order
    // of play (tag 23). The decoder rule of the tag applies.
    pub fn with_close_order(mut self, close_order: Vec<CloseChannelOrder>) -> Result<Self, String> {
        CloseTurns::from_entries(&close_order).map_err(|error| error.to_string())?;
        self.close_order = close_order;
        Ok(self)
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5, part 3a).
    pub fn close_order(&self) -> &[CloseChannelOrder] { &self.close_order }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5, part 3a): the firings of
    // the close (tag 22). The decoder rule of the tag applies.
    pub fn with_close_firings(mut self, close_firings: Vec<FiringUsage>) -> Result<Self, String> {
        let mut encoded = Vec::with_capacity(close_firings.len());
        encoded.extend(close_firings.iter().map(firing_to_proto));
        check_close_firings(&encoded)?;
        self.close_firings = close_firings;
        Ok(self)
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5, part 3a).
    pub fn close_firings(&self) -> &[FiringUsage] { &self.close_firings }

    pub fn with_gate(mut self, gate: Vec<GateEntry>) -> Result<Self, String> {
        if !gate.is_empty() && gate.len() != self.entries.len() {
            return Err("a record holds one gate entry per envelope".into());
        }
        for (entry, g) in self.entries.iter().zip(&gate) {
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4).
            // if entry.executed.envelope_id != g.envelope_sig {
            if entry.executed.envelope_id != g.deploy_id {
                return Err("the gate entries follow the envelope order".into());
            }
        }
        self.gate = gate;
        Ok(self)
    }

    pub fn gate(&self) -> &[GateEntry] { &self.gate }

    pub fn with_settlement(mut self, settlement: Settlement) -> Self {
        self.settlement = Some(settlement);
        self
    }

    pub fn settlement(&self) -> Option<&Settlement> { self.settlement.as_ref() }

    pub fn mid_root(&self) -> &StateHash { &self.mid_root }

    pub fn entries(&self) -> &[RecordEntry] { &self.entries }

    pub fn system_deploys(&self) -> &[ProcessedSystemDeploy] { &self.system_deploys }

    pub fn executed(&self) -> Vec<ExecutedEnvelope> {
        self.entries
            .iter()
            .map(|entry| entry.executed.clone())
            .collect()
    }

    fn to_proto(&self) -> BlockRecordProto {
        BlockRecordProto {
            target: self.target.clone(),
            pre_root: self.pre_root.clone(),
            mid_root: self.mid_root.clone(),
            post_root: self.post_root.clone(),
            entries: self.entries.iter().map(entry_to_proto).collect(),
            system_deploys: self
                .system_deploys
                .iter()
                .cloned()
                .map(ProcessedSystemDeploy::to_proto)
                .collect(),
            gate: self.gate.iter().map(GateEntry::to_proto).collect(),
            settlement: self.settlement.as_ref().map(Settlement::to_proto),
            void_reason: self.void_reason.map_or(0, VoidReason::tag),
            close_phlo: self.close_phlo,
            // Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5, part 3a).
            close_firings: self.close_firings.iter().map(firing_to_proto).collect(),
            close_order: self.close_order.clone(),
        }
    }

    fn from_proto(proto: BlockRecordProto) -> Result<Self, String> {
        let entries = proto
            .entries
            .into_iter()
            .map(entry_from_proto)
            .collect::<Result<Vec<_>, _>>()?;
        let system_deploys = proto
            .system_deploys
            .into_iter()
            .map(ProcessedSystemDeploy::from_proto)
            .collect::<Result<Vec<_>, _>>()?;
        let gate = proto
            .gate
            .into_iter()
            .map(GateEntry::from_proto)
            .collect::<Result<Vec<_>, _>>()?;
        let void_reason = VoidReason::from_tag(proto.void_reason)?;
        let mut record = BlockRecord::new(
            proto.target,
            proto.pre_root,
            proto.mid_root,
            proto.post_root,
            entries,
            system_deploys,
        )?
        .with_gate(gate)
        .and_then(|record| match proto.settlement {
            Some(s) => Settlement::from_proto(s).map(|s| record.with_settlement(s)),
            None => Ok(record),
        })?;
        if let Some(reason) = void_reason {
            let failed_close = matches!(record.system_deploys.as_slice(), [
                ProcessedSystemDeploy::Failed { .. }
            ]);
            let traced = if reason == VoidReason::CloseFailed {
                failed_close
            } else {
                record.system_deploys.is_empty()
            };
            if record.post_root != record.pre_root || !traced || proto.close_phlo != 0 {
                return Err(
                    "a void record leaves the state unchanged, records no close cost, and only a (d) record carries its failed close"
                        .into(),
                );
            }
            let voided = record
                .entries
                .iter()
                .all(|e| e.executed.outcome == EnvelopeOutcome::Voided);
            if (reason == VoidReason::CloseFailed) == voided && !record.entries.is_empty() {
                return Err("only a record voided before its runs marks its envelopes void".into());
            }
        }
        record.void_reason = void_reason;
        record.close_phlo = proto.close_phlo;
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5, part 3a): the decoder
        // rules of tags 22 and 23 (recording format revision 1, "Block record"; revision 2,
        // section 2).
        check_close_firings(&proto.close_firings)?;
        let mut close_firings = Vec::with_capacity(proto.close_firings.len());
        for firing in proto.close_firings {
            close_firings.push(firing_from_proto(firing)?);
        }
        record.close_firings = close_firings;
        CloseTurns::from_entries(&proto.close_order).map_err(|error| error.to_string())?;
        record.close_order = proto.close_order;
        Ok(record)
    }
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5, part 3a): the decoder rule of
// tag 22: `charged <= bound`, `exhausted` implies `charged = bound`, and the entries are in
// non-decreasing order of their encoding, so the list is a sorted multiset.
fn check_close_firings(firings: &[FiringUsageProto]) -> Result<(), String> {
    let mut previous: Option<Vec<u8>> = None;
    for firing in firings {
        if firing.charged > firing.bound {
            return Err("a close firing charges more than its bound".into());
        }
        if firing.exhausted && firing.charged != firing.bound {
            return Err("an exhausted close firing charges its bound".into());
        }
        let encoded = firing.encode_to_vec();
        if previous
            .as_ref()
            .is_some_and(|previous| *previous > encoded)
        {
            return Err("the close firings are not in the order of their encoding".into());
        }
        previous = Some(encoded);
    }
    Ok(())
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5, part 3a).
fn firing_to_proto(firing: &FiringUsage) -> FiringUsageProto {
    let mut payer = Vec::with_capacity(firing.payer.len());
    payer.extend(firing.payer.iter().map(|key| Bytes::copy_from_slice(key)));
    FiringUsageProto {
        firing_id: Bytes::copy_from_slice(&firing.firing_id),
        payer,
        bound: firing.bound,
        charged: firing.charged,
        exhausted: firing.exhausted,
    }
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5, part 3c; request R-10): puts
// close firings in the order of their encoding, the order of tag 22, so that two lists of the same
// firings are equal.
pub fn sort_close_firings(firings: &mut [FiringUsage]) {
    firings.sort_by_cached_key(|firing| firing_to_proto(firing).encode_to_vec());
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5, part 3a): a firing id and each
// payer key are 32 bytes.
fn firing_from_proto(proto: FiringUsageProto) -> Result<FiringUsage, String> {
    fn key(bytes: &Bytes) -> Result<[u8; 32], String> {
        bytes
            .as_ref()
            .try_into()
            .map_err(|_| format!("a close firing key is {} bytes, not 32", bytes.len()))
    }
    let mut payer = Vec::with_capacity(proto.payer.len());
    for custody in &proto.payer {
        payer.push(key(custody)?);
    }
    Ok(FiringUsage {
        firing_id: key(&proto.firing_id)?,
        payer,
        bound: proto.bound,
        charged: proto.charged,
        exhausted: proto.exhausted,
    })
}

fn entry_to_proto(entry: &RecordEntry) -> RecordEntryProto {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3, 4 and 6). The replaced
    // lines were `envelope_id: entry.executed.envelope_id.clone()`,
    // `compute_phlo: entry.executed.compute_phlo`,
    // `surfaces: surface::to_proto(&entry.executed.surfaces)` and
    // `work: surface::to_proto(&entry.executed.work)`.
    RecordEntryProto {
        envelope_id: Bytes::copy_from_slice(entry.executed.envelope_id.as_ref()),
        outcome: entry.executed.outcome.tag(),
        byte_phlo: entry.executed.byte_phlo,
        user_log: entry
            .executed
            .user_log
            .iter()
            .map(Event::to_proto)
            .collect(),
        comm_phlo: entry.executed.comm_phlo,
        footprint: entry.executed.footprint.to_proto(),
        // Added by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5).
        native_recording: entry.executed.evidence.recording.clone(),
        native_operations: entry.executed.evidence.operations.clone(),
        bound_source: bound_source_tag(entry.executed.evidence.bound_source),
    }
}

fn entry_from_proto(proto: RecordEntryProto) -> Result<RecordEntry, String> {
    Ok(RecordEntry {
        executed: ExecutedEnvelope {
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3, 4 and 6). The
            // replaced lines were `envelope_id: proto.envelope_id`,
            // `compute_phlo: proto.compute_phlo`, `surfaces: surface::from_proto(proto.surfaces)?`
            // and `work: surface::from_proto(proto.work)?`.
            envelope_id: deploy_id_from_bytes(&proto.envelope_id)?,
            outcome: EnvelopeOutcome::from_tag(proto.outcome)?,
            comm_phlo: proto.comm_phlo,
            byte_phlo: proto.byte_phlo,
            user_log: proto
                .user_log
                .into_iter()
                .map(Event::from_proto)
                .collect::<Result<Vec<_>, _>>()?,
            footprint: Footprint::from_proto(proto.footprint)?,
            // Added by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5).
            evidence: NativeEvidence {
                recording: proto.native_recording,
                operations: proto.native_operations,
                bound_source: bound_source_from_tag(proto.bound_source)?,
            },
        },
    })
}

impl ExecutionRecord for BlockRecord {
    fn target(&self) -> &BlockHash { &self.target }

    fn pre_root(&self) -> &StateHash { &self.pre_root }

    fn post_root(&self) -> &StateHash { &self.post_root }

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4).
    // fn envelope_ids(&self) -> &[Bytes] { &self.envelope_ids }
    fn envelope_ids(&self) -> &[DeployIdV6] { &self.envelope_ids }

    fn void_reason(&self) -> Option<VoidReason> { self.void_reason }

    fn ran(&self) -> Vec<bool> {
        self.entries
            .iter()
            .map(|entry| {
                !matches!(
                    entry.executed.outcome,
                    EnvelopeOutcome::NotRun | EnvelopeOutcome::Voided
                )
            })
            .collect()
    }

    fn encode(&self) -> Bytes { Bytes::from(self.to_proto().encode_to_vec()) }

    fn decode(bytes: &[u8]) -> Result<Self, String> {
        let proto = BlockRecordProto::decode(bytes).map_err(|e| e.to_string())?;
        if proto.encode_to_vec() != bytes {
            return Err("a v6 record must be canonically encoded".to_string());
        }
        Self::from_proto(proto)
    }

    fn encoded_len(&self) -> usize { self.to_proto().encoded_len() }
}

#[cfg(test)]
mod tests {
    use shared::rust::u256::U256;

    use super::*;

    fn b(s: &str) -> Bytes { Bytes::copy_from_slice(s.as_bytes()) }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 4): records key envelopes by
    // DeployIdV6.
    fn id(n: u8) -> DeployIdV6 {
        DeployIdV6::try_from([n; 32].as_slice()).expect("a 32-byte deploy id")
    }

    fn log_event() -> Event {
        Event::Consume(
            models::rust::casper::protocol::casper_message::ConsumeEvent {
                channels_hashes: vec![b("channel")],
                hash: b("consume"),
                persistent: false,
            },
        )
    }

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3, 4 and 6). The replaced
    // lines were `fn entry(id: &str, outcome: EnvelopeOutcome) -> RecordEntry {`,
    // `envelope_id: b(id)`, `compute_phlo: 12`, `surfaces: Vec::new()` and `work: Vec::new()`.
    fn entry(n: u8, outcome: EnvelopeOutcome) -> RecordEntry {
        RecordEntry {
            executed: ExecutedEnvelope {
                envelope_id: id(n),
                outcome,
                comm_phlo: 3,
                byte_phlo: 12,
                user_log: vec![log_event()],
                footprint: Default::default(),
                // Added by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5).
                evidence: NativeEvidence::default(),
            },
        }
    }

    fn record() -> BlockRecord {
        BlockRecord::new(
            b("target"),
            b("pre"),
            b("mid"),
            b("post"),
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4). The replaced keys
            // were "a", "b" and "c".
            vec![
                entry(1, EnvelopeOutcome::Completed),
                entry(2, EnvelopeOutcome::Conflicted),
                entry(3, EnvelopeOutcome::UserFailure),
            ],
            Vec::new(),
        )
        .unwrap()
    }

    #[test]
    fn a_block_record_round_trips() {
        let record = record();
        let decoded = BlockRecord::decode(&record.encode()).unwrap();
        assert_eq!(decoded, record);
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3, 4 and 6).
        // assert_eq!(decoded.envelope_ids(), &[b("a"), b("b"), b("c")]);
        assert_eq!(decoded.envelope_ids(), &[id(1), id(2), id(3)]);
        assert_eq!(record.to_proto().entries[0].byte_phlo, 12);
        assert_eq!(decoded.mid_root(), &b("mid"));
        assert_eq!(decoded.encoded_len(), record.encode().len());
    }

    #[test]
    fn a_non_canonical_encoding_is_refused() {
        let mut bytes = record().encode().to_vec();
        bytes.extend_from_slice(&[0x08, 0x01]);
        assert!(BlockRecord::decode(&bytes).is_err());
    }

    #[test]
    fn an_unknown_outcome_is_refused() {
        let mut proto = record().to_proto();
        proto.entries[0].outcome = 4;
        assert!(BlockRecord::decode(&proto.encode_to_vec()).is_err());
    }

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 4). The replaced lines
    // were `fn gate_entry(id: &str, admitted: bool) -> GateEntry {`, `envelope_sig: b(id)`,
    // `need: 300`, `have: 20` and `amount: 300`.
    fn gate_entry(n: u8, admitted: bool) -> GateEntry {
        use super::super::gate::{Commitment, Refusal, Verdict};
        GateEntry {
            deploy_id: id(n),
            delta: 100,
            verdict: if admitted {
                Verdict::Admitted
            } else {
                Verdict::Refused(Refusal::InsufficientFunds {
                    wallet: vec![7; 32],
                    need: U256::from_u64(300),
                    have: U256::from_u64(20),
                })
            },
            commitments: if admitted {
                vec![Commitment {
                    wallet: vec![7; 32],
                    amount: U256::from_u64(300),
                }]
            } else {
                Vec::new()
            },
        }
    }

    #[test]
    fn the_gate_entries_ride_in_field_11() {
        let gated = record()
            .with_gate(vec![
                gate_entry(1, true),
                gate_entry(2, true),
                gate_entry(3, false),
            ])
            .unwrap();
        let decoded = BlockRecord::decode(&gated.encode()).unwrap();
        assert_eq!(decoded, gated);
        assert_eq!(decoded.gate().len(), 3);
        assert_eq!(gated.to_proto().gate.len(), 3);
        assert!(record().with_gate(vec![gate_entry(1, true)]).is_err());
        assert!(record()
            .with_gate(vec![
                gate_entry(2, true),
                gate_entry(1, true),
                gate_entry(3, true),
            ])
            .is_err());
        assert_eq!(BlockRecord::decode(&record().encode()).unwrap().gate(), &[]);
    }

    #[test]
    fn the_close_cost_rides_in_field_20_and_a_void_record_has_none() {
        let closed = record().with_close_phlo(41_000);
        let proto = closed.to_proto();
        assert_eq!(proto.close_phlo, 41_000);
        let decoded = BlockRecord::decode(&closed.encode()).unwrap();
        assert_eq!(decoded.close_phlo(), 41_000);
        assert_eq!(decoded, closed);
        assert_ne!(decoded, record());
        let mut void =
            BlockRecord::voided(b("t"), b("pre"), &[id(1)], VoidReason::SlashRecords).to_proto();
        assert!(BlockRecord::from_proto(void.clone()).is_ok());
        void.close_phlo = 1;
        assert!(BlockRecord::from_proto(void).is_err());
        assert_eq!(
            record().with_close_phlo(9).with_failed_close().close_phlo(),
            0
        );
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 4): a record key is a DeployIdV6.
    #[test]
    fn a_record_key_that_is_not_a_deploy_id_is_refused() {
        let mut proto = record().to_proto();
        proto.entries[0].envelope_id = b("a");
        assert!(BlockRecord::decode(&proto.encode_to_vec()).is_err());
        proto.entries[0].envelope_id = Bytes::copy_from_slice(&[1u8; 33]);
        assert!(BlockRecord::decode(&proto.encode_to_vec()).is_err());
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 6): tags 6, 18 and 19 of
    // an entry are reserved, so a record that carries one is not canonical.
    #[test]
    fn a_record_refuses_the_reserved_entry_tags() {
        let record_with = |extra: &[u8]| {
            let mut entry = Vec::with_capacity(34 + extra.len());
            entry.extend_from_slice(&[0x0a, 0x20]);
            entry.extend_from_slice(&[1u8; 32]);
            entry.extend_from_slice(extra);
            let mut bytes = Vec::with_capacity(2 + entry.len());
            bytes.push(0x2a);
            bytes.push(u8::try_from(entry.len()).expect("a short entry"));
            bytes.extend_from_slice(&entry);
            bytes
        };
        let plain = BlockRecord::decode(&record_with(&[])).expect("an entry with only its key");
        assert_eq!(plain.envelope_ids(), &[id(1)]);
        for reserved in [
            &[0x30, 0x0c][..],
            &[0x92, 0x01, 0x00][..],
            &[0x9a, 0x01, 0x00][..],
        ] {
            assert!(BlockRecord::decode(&record_with(reserved)).is_err());
        }
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5): the evidence of
    // a run rides in tags 21-23 of its entry, the outcomes 8 and 9 round trip, and an unknown
    // bound source is refused (S5).
    #[test]
    fn the_run_evidence_and_the_new_outcomes_round_trip() {
        let mut evidenced = entry(1, EnvelopeOutcome::CertificateOverrun);
        evidenced.executed.evidence = NativeEvidence {
            recording: b("recording"),
            operations: b("operations"),
            bound_source: NativeBoundSource::Certificate,
        };
        let record = BlockRecord::new(
            b("target"),
            b("pre"),
            b("mid"),
            b("post"),
            vec![evidenced, entry(2, EnvelopeOutcome::FiringExhausted)],
            Vec::new(),
        )
        .expect("a record with two entries");
        let decoded = BlockRecord::decode(&record.encode()).expect("the record decodes");
        assert_eq!(decoded, record);
        let proto = record.to_proto();
        assert_eq!(proto.entries[0].outcome, 8);
        assert_eq!(proto.entries[1].outcome, 9);
        assert_eq!(proto.entries[0].native_recording, b("recording"));
        assert_eq!(proto.entries[0].native_operations, b("operations"));
        assert_eq!(proto.entries[0].bound_source, 1);
        assert_eq!(proto.entries[1].bound_source, 0);
        let mut unknown = proto;
        unknown.entries[0].bound_source = 2;
        assert!(BlockRecord::decode(&unknown.encode_to_vec()).is_err());
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5, part 3a): the helpers of
    // the tests of tags 22 and 23.
    fn channel_order(channel: u8, steps: &[u8]) -> CloseChannelOrder {
        let mut ids = Vec::with_capacity(steps.len());
        ids.extend(steps.iter().map(|step| vec![*step; 32]));
        CloseChannelOrder {
            channel: vec![channel; 32],
            steps: ids,
        }
    }

    fn close_firing(id: u8, bound: u64, charged: u64, exhausted: bool) -> FiringUsage {
        FiringUsage {
            firing_id: [id; 32],
            payer: vec![[7; 32], [9; 32]],
            bound,
            charged,
            exhausted,
        }
    }

    fn decodes_with(edit: impl FnOnce(&mut BlockRecordProto)) -> Result<BlockRecord, String> {
        let mut proto = record().to_proto();
        edit(&mut proto);
        BlockRecord::decode(&proto.encode_to_vec())
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5, part 3a): tags 22 and 23
    // round trip, and a failed close keeps both (recording format revision 2, section 7, "Record").
    #[test]
    fn the_close_firings_and_the_close_order_ride_in_tags_22_and_23_and_a_failed_close_keeps_them()
    {
        let firings = vec![close_firing(1, 10, 4, false), close_firing(2, 6, 6, true)];
        let order = vec![channel_order(3, &[1, 2]), channel_order(5, &[3])];
        let closed = record()
            .with_close_firings(firings.clone())
            .expect("sorted firings within their bounds")
            .with_close_order(order.clone())
            .expect("a well-formed close order");
        let proto = closed.to_proto();
        assert_eq!(proto.close_firings.len(), 2);
        assert_eq!(proto.close_order, order);
        let decoded = BlockRecord::decode(&closed.encode()).expect("the record decodes");
        assert_eq!(decoded, closed);
        assert_eq!(decoded.close_firings(), firings.as_slice());
        assert_eq!(decoded.close_order(), order.as_slice());
        let failed = closed.with_failed_close();
        assert_eq!(failed.close_firings(), firings.as_slice());
        assert_eq!(failed.close_order(), order.as_slice());
        assert_eq!(
            BlockRecord::decode(&record().encode())
                .expect("no close")
                .close_order(),
            &[]
        );
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5, part 3a): the decoder rule
    // of tag 23 (recording format revision 2, section 2): channels strictly ascending, every list
    // non-empty, every id 32 bytes. `CloseTurns::from_entries` is the one decoder, so a record and
    // the close replay apply the same rule.
    #[test]
    fn close_order_decoder_rejects_unsorted_channels_or_empty_lists() {
        assert!(decodes_with(
            |p| p.close_order = vec![channel_order(3, &[1]), channel_order(5, &[2])]
        )
        .is_ok());
        let unsorted =
            decodes_with(|p| p.close_order = vec![channel_order(5, &[1]), channel_order(3, &[2])]);
        assert!(unsorted.is_err(), "channels in descending order");
        let repeated =
            decodes_with(|p| p.close_order = vec![channel_order(3, &[1]), channel_order(3, &[2])]);
        assert!(
            repeated.is_err(),
            "a channel twice is not strictly ascending"
        );
        let empty = decodes_with(|p| p.close_order = vec![channel_order(3, &[])]);
        assert!(empty.is_err(), "a list with no step");
        let short_channel = decodes_with(|p| {
            let mut entry = channel_order(3, &[1]);
            entry.channel.pop();
            p.close_order = vec![entry];
        });
        assert!(short_channel.is_err(), "a channel id of 31 bytes");
        let long_step = decodes_with(|p| {
            let mut entry = channel_order(3, &[1]);
            entry.steps[0].push(0);
            p.close_order = vec![entry];
        });
        assert!(long_step.is_err(), "a step id of 33 bytes");
        assert!(record()
            .with_close_order(vec![channel_order(3, &[])])
            .is_err());
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5, part 3a): open question 13
    // and R3-9: tag 23 has no count bound. Only the stream bound at receive bounds its bytes.
    #[test]
    fn close_order_decodes_any_count_within_the_message_size() {
        const IDS: usize = 50_000;
        const CHANNELS: usize = 2_000;
        let mut long = Vec::with_capacity(IDS);
        for index in 0..IDS {
            let mut id = vec![0u8; 32];
            id[..8].copy_from_slice(&(index as u64).to_be_bytes());
            long.push(id);
        }
        let mut order = Vec::with_capacity(CHANNELS + 1);
        order.push(CloseChannelOrder {
            channel: vec![0; 32],
            steps: long,
        });
        for index in 1..=CHANNELS {
            let mut channel = vec![0u8; 32];
            channel[..8].copy_from_slice(&(index as u64).to_be_bytes());
            order.push(CloseChannelOrder {
                channel,
                steps: vec![vec![1; 32]],
            });
        }
        let closed = record().with_close_order(order).expect("no count bound");
        let decoded = BlockRecord::decode(&closed.encode()).expect("the record decodes");
        assert_eq!(decoded.close_order().len(), CHANNELS + 1);
        assert_eq!(decoded.close_order()[0].steps.len(), IDS);
        assert_eq!(decoded, closed);
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5, part 3a): tag 22 is a
    // sorted multiset (recording format revision 1, point 6; model 6.3 invariant
    // `FiringsListOrderFree`, control `FinishOrderList`): entries in the order of their encoding,
    // with repeats, decode; the same entries out of that order are rejected.
    #[test]
    fn close_firings_are_a_sorted_multiset() {
        let mut firings = vec![
            close_firing(2, 6, 6, true),
            close_firing(1, 10, 4, false),
            close_firing(1, 10, 4, false),
        ];
        firings.sort_by_key(|firing| firing_to_proto(firing).encode_to_vec());
        let closed = record()
            .with_close_firings(firings.clone())
            .expect("a sorted multiset");
        let decoded = BlockRecord::decode(&closed.encode()).expect("the record decodes");
        assert_eq!(decoded.close_firings(), firings.as_slice());
        let mut reversed = firings.clone();
        reversed.reverse();
        assert!(record().with_close_firings(reversed.clone()).is_err());
        let mut encoded = Vec::with_capacity(reversed.len());
        encoded.extend(reversed.iter().map(firing_to_proto));
        assert!(decodes_with(|p| p.close_firings = encoded).is_err());
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5, part 3a): the decoder rule
    // of tag 22 (recording format revision 1, "Block record"): `charged <= bound`, and an exhausted
    // firing charges its bound. Keys are 32 bytes.
    #[test]
    fn close_firings_decoder_rejects_charged_above_bound() {
        let above = firing_to_proto(&close_firing(1, 5, 6, false));
        assert!(decodes_with(|p| p.close_firings = vec![above]).is_err());
        let below = firing_to_proto(&close_firing(1, 5, 4, true));
        assert!(
            decodes_with(|p| p.close_firings = vec![below]).is_err(),
            "an exhausted firing below its bound"
        );
        let at = firing_to_proto(&close_firing(1, 5, 5, true));
        assert!(decodes_with(|p| p.close_firings = vec![at]).is_ok());
        let mut short = firing_to_proto(&close_firing(1, 5, 4, false));
        short.firing_id = Bytes::copy_from_slice(&[1u8; 31]);
        assert!(decodes_with(|p| p.close_firings = vec![short]).is_err());
        let mut long_payer = firing_to_proto(&close_firing(1, 5, 4, false));
        long_payer.payer[0] = Bytes::copy_from_slice(&[7u8; 33]);
        assert!(decodes_with(|p| p.close_firings = vec![long_payer]).is_err());
        assert!(record()
            .with_close_firings(vec![close_firing(1, 5, 6, false)])
            .is_err());
    }
}
