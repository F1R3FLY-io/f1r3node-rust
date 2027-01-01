// See models/src/main/scala/coop/rchain/casper/protocol/CasperMessage.scala

use std::ops::Range;

use crypto::rust::public_key::PublicKey;
use crypto::rust::signatures::signatures_alg::SignaturesAlgFactory;
use crypto::rust::signatures::signed::{Signed, ToMessage};
use num_bigint::BigInt;
use prost::Message;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::{Blake2b256Hash, LENGTH as HASH_LENGTH};
use rspace_plus_plus::rspace::state::rspace_exporter::RSpaceExporterInstance;
use shared::rust::token_amount::TokenAmount;
use shared::rust::{Byte, ByteVector};

use crate::casper::system_deploy_data_proto::SystemDeploy;
use crate::casper::*;
use crate::rhoapi::PCost;
use crate::rust::casper::pretty_printer::PrettyPrinter;

// TODO: Use type ByteString from models crate
type ByteString = prost::bytes::Bytes;

#[derive(Clone, Debug, PartialEq)]
pub enum CasperMessage {
    BlockHashMessage(BlockHashMessage),
    BlockMessage(BlockMessage),
    ApprovedBlockCandidate(ApprovedBlockCandidate),
    ApprovedBlock(ApprovedBlock),
    ApprovedBlockRequest(ApprovedBlockRequest),
    BlockApproval(BlockApproval),
    BlockRequest(BlockRequest),
    BlockPrunedResponse(BlockPrunedResponse),
    ForkChoiceTipRequest(ForkChoiceTipRequest),
    RecoveryAnswer(RecoveryAnswer),
    HasBlock(HasBlock),
    HasBlockRequest(HasBlockRequest),
    NoApprovedBlockAvailable(NoApprovedBlockAvailable),
    UnapprovedBlock(UnapprovedBlock),
    // Last finalized state messages
    StoreItemsMessageRequest(StoreItemsMessageRequest),
    StoreItemsMessage(StoreItemsMessage),
    StoreItemsPrunedResponse(StoreItemsPrunedResponse),
    // Snapshot chunk-fetch (Wave 3, Phase 7b-1).
    GetSnapshotChunkRequest(GetSnapshotChunkRequest),
    SnapshotChunkResponse(SnapshotChunkResponse),
    HasSnapshotRequest(HasSnapshotRequest),
    HasSnapshot(HasSnapshot),
    // Between-snapshot WAL payload fetch (Wave 3, Phase 7b-2).
    GetWalPayloadRequest(GetWalPayloadRequest),
    WalPayloadResponse(WalPayloadResponse),
    HasWalPayloadRequest(HasWalPayloadRequest),
    HasWalPayload(HasWalPayload),
    HandoffRecordsRequest(HandoffRecordsRequest),
    HandoffRecordsResponse(HandoffRecordsResponse),
}

impl CasperMessage {
    /// Convert from individual proto message types to CasperMessage
    /// This matches the Scala CasperMessage.from method behavior
    pub fn from_block_hash_message(proto: BlockHashMessageProto) -> Self {
        CasperMessage::BlockHashMessage(BlockHashMessage::from_proto(proto))
    }

    pub fn from_block_message(proto: BlockMessageProto) -> Result<Self, String> {
        Ok(CasperMessage::BlockMessage(BlockMessage::from_proto(
            proto,
        )?))
    }

    pub fn from_approved_block_candidate(
        proto: ApprovedBlockCandidateProto,
    ) -> Result<Self, String> {
        Ok(CasperMessage::ApprovedBlockCandidate(
            ApprovedBlockCandidate::from_proto(proto)?,
        ))
    }

    pub fn from_approved_block(proto: ApprovedBlockProto) -> Result<Self, String> {
        Ok(CasperMessage::ApprovedBlock(ApprovedBlock::from_proto(
            proto,
        )?))
    }

    pub fn from_approved_block_request(proto: ApprovedBlockRequestProto) -> Self {
        CasperMessage::ApprovedBlockRequest(ApprovedBlockRequest::from_proto(proto))
    }

    pub fn from_block_approval(proto: BlockApprovalProto) -> Result<Self, String> {
        Ok(CasperMessage::BlockApproval(BlockApproval::from_proto(
            proto,
        )?))
    }

    pub fn from_block_request(proto: BlockRequestProto) -> Self {
        CasperMessage::BlockRequest(BlockRequest::from_proto(proto))
    }

    pub fn from_block_pruned_response(proto: BlockPrunedResponseProto) -> Self {
        CasperMessage::BlockPrunedResponse(BlockPrunedResponse::from_proto(proto))
    }

    pub fn from_fork_choice_tip_request(proto: ForkChoiceTipRequestProto) -> Self {
        CasperMessage::ForkChoiceTipRequest(ForkChoiceTipRequest::from_proto(proto))
    }

    pub fn from_has_block(proto: HasBlockProto) -> Self {
        CasperMessage::HasBlock(HasBlock::from_proto(proto))
    }

    pub fn from_has_block_request(proto: HasBlockRequestProto) -> Self {
        CasperMessage::HasBlockRequest(HasBlockRequest::from_proto(proto))
    }

    pub fn from_no_approved_block_available(proto: NoApprovedBlockAvailableProto) -> Self {
        CasperMessage::NoApprovedBlockAvailable(NoApprovedBlockAvailable::from_proto(proto))
    }

    pub fn from_unapproved_block(proto: UnapprovedBlockProto) -> Result<Self, String> {
        Ok(CasperMessage::UnapprovedBlock(UnapprovedBlock::from_proto(
            proto,
        )?))
    }

    pub fn from_store_items_message_request(
        proto: StoreItemsMessageRequestProto,
    ) -> Result<Self, String> {
        Ok(CasperMessage::StoreItemsMessageRequest(
            StoreItemsMessageRequest::from_proto(proto)?,
        ))
    }

    pub fn from_store_items_message(proto: StoreItemsMessageProto) -> Result<Self, String> {
        Ok(CasperMessage::StoreItemsMessage(
            StoreItemsMessage::from_proto(proto)?,
        ))
    }

    pub fn from_store_items_pruned_response(
        proto: StoreItemsPrunedResponseProto,
    ) -> Result<Self, String> {
        Ok(CasperMessage::StoreItemsPrunedResponse(
            StoreItemsPrunedResponse::from_proto(proto)?,
        ))
    }

    pub fn from_get_snapshot_chunk_request(proto: GetSnapshotChunkRequestProto) -> Self {
        CasperMessage::GetSnapshotChunkRequest(GetSnapshotChunkRequest::from_proto(proto))
    }

    pub fn from_snapshot_chunk_response(proto: SnapshotChunkResponseProto) -> Self {
        CasperMessage::SnapshotChunkResponse(SnapshotChunkResponse::from_proto(proto))
    }

    pub fn from_has_snapshot_request(proto: HasSnapshotRequestProto) -> Self {
        CasperMessage::HasSnapshotRequest(HasSnapshotRequest::from_proto(proto))
    }

    pub fn from_has_snapshot(proto: HasSnapshotProto) -> Self {
        CasperMessage::HasSnapshot(HasSnapshot::from_proto(proto))
    }

    pub fn from_get_wal_payload_request(proto: GetWalPayloadRequestProto) -> Self {
        CasperMessage::GetWalPayloadRequest(GetWalPayloadRequest::from_proto(proto))
    }

    pub fn from_wal_payload_response(proto: WalPayloadResponseProto) -> Self {
        CasperMessage::WalPayloadResponse(WalPayloadResponse::from_proto(proto))
    }

    pub fn from_has_wal_payload_request(proto: HasWalPayloadRequestProto) -> Self {
        CasperMessage::HasWalPayloadRequest(HasWalPayloadRequest::from_proto(proto))
    }

    pub fn from_has_wal_payload(proto: HasWalPayloadProto) -> Self {
        CasperMessage::HasWalPayload(HasWalPayload::from_proto(proto))
    }

    pub fn from_recovery_answer(proto: RecoveryAnswerProto) -> Result<Self, String> {
        Ok(CasperMessage::RecoveryAnswer(RecoveryAnswer::from_proto(
            proto,
        )?))
    }

    pub fn from_handoff_records_request(proto: HandoffRecordsRequestProto) -> Self {
        CasperMessage::HandoffRecordsRequest(HandoffRecordsRequest::from_proto(proto))
    }

    pub fn from_handoff_records_response(
        proto: HandoffRecordsResponseProto,
    ) -> Result<Self, String> {
        Ok(CasperMessage::HandoffRecordsResponse(
            HandoffRecordsResponse::from_proto(proto)?,
        ))
    }
}

// TODO: Remove all into() and to_vec() once we have correct ByteString type in the models crate
#[derive(Clone, Debug, PartialEq)]
pub struct HasBlockRequest {
    pub hash: ByteString,
}

impl HasBlockRequest {
    pub fn from_proto(proto: HasBlockRequestProto) -> Self { Self { hash: proto.hash } }

    pub fn to_proto(self) -> HasBlockRequestProto { HasBlockRequestProto { hash: self.hash } }
}

#[derive(Clone, Debug, PartialEq)]
pub struct HasBlock {
    pub hash: ByteString,
}

impl HasBlock {
    pub fn from_proto(proto: HasBlockProto) -> Self { Self { hash: proto.hash } }

    pub fn to_proto(self) -> HasBlockProto { HasBlockProto { hash: self.hash } }
}

#[derive(Clone, Debug, PartialEq)]
pub struct BlockRequest {
    pub hash: ByteString,
}

impl BlockRequest {
    pub fn from_proto(proto: BlockRequestProto) -> Self { Self { hash: proto.hash } }

    pub fn to_proto(self) -> BlockRequestProto { BlockRequestProto { hash: self.hash } }
}

/// Peer's "this block has been retention-swept past my horizon" answer to a
/// `BlockRequest`. Mirrors the client-API [`BlockPrunedError`] onto the
/// peer-to-peer wire so a requester can tell deleted history from a late
/// delivery. See `BlockPrunedResponseProto` for the field semantics.
#[derive(Clone, Debug, PartialEq)]
pub struct BlockPrunedResponse {
    pub hash: ByteString,
    pub block_height: i64,
    pub prune_floor: i64,
}

impl BlockPrunedResponse {
    pub fn from_proto(proto: BlockPrunedResponseProto) -> Self {
        Self {
            hash: proto.hash,
            block_height: proto.block_height,
            prune_floor: proto.prune_floor,
        }
    }

    pub fn to_proto(self) -> BlockPrunedResponseProto {
        BlockPrunedResponseProto {
            hash: self.hash,
            block_height: self.block_height,
            prune_floor: self.prune_floor,
        }
    }
}

// --- Snapshot chunk-fetch (Wave 3, Phase 7b-1) ---------------
//
// Joiners fetch a finalized snapshot in 4 MiB chunks keyed by
// `(block_hash, chunk_index)`.  The response carries the raw
// chunk bytes, its Blake2b256 hash, the Merkle root anchor over
// all chunk hashes, the total chunk count, and the chunk's
// bottom-up Merkle inclusion proof against the root.  The
// requester rehashes `chunk_bytes` locally and verifies the
// proof against the anchored root before accepting the chunk.

/// One step of a bottom-up Merkle inclusion proof.
/// `is_sibling_right = true` means the sibling is the RIGHT
/// child at this level (concat order: `current || sibling`);
/// `false` means the sibling is the LEFT child (`sibling ||
/// current`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MerkleProofStep {
    pub sibling_hash: ByteString,
    pub is_sibling_right: bool,
}

impl MerkleProofStep {
    pub fn from_proto(proto: MerkleProofStepProto) -> Self {
        Self {
            sibling_hash: proto.sibling_hash,
            is_sibling_right: proto.is_sibling_right,
        }
    }

    pub fn to_proto(self) -> MerkleProofStepProto {
        MerkleProofStepProto {
            sibling_hash: self.sibling_hash,
            is_sibling_right: self.is_sibling_right,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct GetSnapshotChunkRequest {
    pub block_hash: ByteString,
    pub chunk_index: u32,
}

impl GetSnapshotChunkRequest {
    pub fn from_proto(proto: GetSnapshotChunkRequestProto) -> Self {
        Self {
            block_hash: proto.block_hash,
            chunk_index: proto.chunk_index,
        }
    }

    pub fn to_proto(self) -> GetSnapshotChunkRequestProto {
        GetSnapshotChunkRequestProto {
            block_hash: self.block_hash,
            chunk_index: self.chunk_index,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnapshotChunkResponse {
    pub block_hash: ByteString,
    pub chunk_index: u32,
    pub chunk_bytes: ByteString,
    pub chunk_hash: ByteString,
    pub merkle_root: ByteString,
    pub chunk_count: u32,
    pub merkle_proof: Vec<MerkleProofStep>,
}

impl SnapshotChunkResponse {
    pub fn from_proto(proto: SnapshotChunkResponseProto) -> Self {
        Self {
            block_hash: proto.block_hash,
            chunk_index: proto.chunk_index,
            chunk_bytes: proto.chunk_bytes,
            chunk_hash: proto.chunk_hash,
            merkle_root: proto.merkle_root,
            chunk_count: proto.chunk_count,
            merkle_proof: proto
                .merkle_proof
                .into_iter()
                .map(MerkleProofStep::from_proto)
                .collect(),
        }
    }

    pub fn to_proto(self) -> SnapshotChunkResponseProto {
        SnapshotChunkResponseProto {
            block_hash: self.block_hash,
            chunk_index: self.chunk_index,
            chunk_bytes: self.chunk_bytes,
            chunk_hash: self.chunk_hash,
            merkle_root: self.merkle_root,
            chunk_count: self.chunk_count,
            merkle_proof: self
                .merkle_proof
                .into_iter()
                .map(MerkleProofStep::to_proto)
                .collect(),
        }
    }
}

/// Joiner → serving validator: "do you have a serveable
/// snapshot for this block?"  Broadcast + point-to-point;
/// serving nodes reply with [`HasSnapshot`] when they can
/// serve it.  Mirrors the [`HasBlockRequest`] / [`HasBlock`]
/// pattern.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct HasSnapshotRequest {
    pub block_hash: ByteString,
}

impl HasSnapshotRequest {
    pub fn from_proto(proto: HasSnapshotRequestProto) -> Self {
        Self {
            block_hash: proto.block_hash,
        }
    }

    pub fn to_proto(self) -> HasSnapshotRequestProto {
        HasSnapshotRequestProto {
            block_hash: self.block_hash,
        }
    }
}

/// Response to [`HasSnapshotRequest`].  Carries `merkle_root`
/// so the joiner can pin an anchor BEFORE issuing per-chunk
/// requests.  Both `merkle_root` and `chunk_count` are
/// ADVISORY — the joiner MUST re-verify `merkle_root` against
/// its locally-anchored root (from block finalization) and
/// expect `chunk_count` to match the actual chunks it later
/// receives via [`GetSnapshotChunkRequest`].  A server
/// reporting an inflated `chunk_count` would be caught by the
/// per-chunk inclusion-proof check during fetch.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct HasSnapshot {
    pub block_hash: ByteString,
    pub merkle_root: ByteString,
    pub chunk_count: u32,
}

impl HasSnapshot {
    pub fn from_proto(proto: HasSnapshotProto) -> Self {
        Self {
            block_hash: proto.block_hash,
            merkle_root: proto.merkle_root,
            chunk_count: proto.chunk_count,
        }
    }

    pub fn to_proto(self) -> HasSnapshotProto {
        HasSnapshotProto {
            block_hash: self.block_hash,
            merkle_root: self.merkle_root,
            chunk_count: self.chunk_count,
        }
    }
}

/// Joiner → serving validator: "please send the raw bytes for
/// this payload hash."  The requested hash is the content
/// address — the joiner recomputes `Blake2b256(payload_bytes)`
/// against the response and compares with the ORIGINAL
/// request's hash (not the echoed field).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct GetWalPayloadRequest {
    pub payload_hash: ByteString,
}

impl GetWalPayloadRequest {
    pub fn from_proto(proto: GetWalPayloadRequestProto) -> Self {
        Self {
            payload_hash: proto.payload_hash,
        }
    }

    pub fn to_proto(self) -> GetWalPayloadRequestProto {
        GetWalPayloadRequestProto {
            payload_hash: self.payload_hash,
        }
    }
}

/// Serving validator → joiner: raw bytes for the requested
/// payload hash.
///
/// # ADVISORY `payload_hash` echo
///
/// The echoed `payload_hash` is a convenience for pipelining
/// (multiple in-flight requests, echo lets the joiner match
/// response → request).  The joiner MUST recompute
/// `Blake2b256(payload_bytes)` and compare against the
/// ORIGINAL request's hash — a server returning mismatched
/// bytes with a correct-looking echoed hash would otherwise
/// skip the real content-integrity check.
///
/// `Hash` is intentionally NOT derived — `payload_bytes` can
/// be up to MAX_PAYLOAD_BYTES (4 MiB) and shouldn't be a
/// HashSet key.  `Eq` IS derived for exact-match comparison
/// in tests + replay-apply correctness checks (where the
/// bytes are already in memory).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WalPayloadResponse {
    pub payload_hash: ByteString,
    pub payload_bytes: ByteString,
}

impl WalPayloadResponse {
    pub fn from_proto(proto: WalPayloadResponseProto) -> Self {
        Self {
            payload_hash: proto.payload_hash,
            payload_bytes: proto.payload_bytes,
        }
    }

    pub fn to_proto(self) -> WalPayloadResponseProto {
        WalPayloadResponseProto {
            payload_hash: self.payload_hash,
            payload_bytes: self.payload_bytes,
        }
    }
}

/// Joiner → serving validator: "do you have bytes for this
/// payload hash?"  Broadcast + point-to-point; serving nodes
/// reply with [`HasWalPayload`] when they can serve it.
/// Mirrors the [`HasSnapshotRequest`] / [`HasSnapshot`]
/// pattern on the payload-fetch side.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct HasWalPayloadRequest {
    pub payload_hash: ByteString,
}

impl HasWalPayloadRequest {
    pub fn from_proto(proto: HasWalPayloadRequestProto) -> Self {
        Self {
            payload_hash: proto.payload_hash,
        }
    }

    pub fn to_proto(self) -> HasWalPayloadRequestProto {
        HasWalPayloadRequestProto {
            payload_hash: self.payload_hash,
        }
    }
}

/// Response to [`HasWalPayloadRequest`].  Carries `payload_size`
/// so the joiner can budget before issuing the full fetch via
/// [`GetWalPayloadRequest`].
///
/// # ADVISORY `payload_size`
///
/// The joiner MUST cap at `MAX_PAYLOAD_BYTES` (4 MiB) regardless
/// of what the server claims here, and the actual response's
/// byte count is the authoritative truth.  A server over-
/// reporting here would get caught by the comm-layer message-
/// size limit before memory pressure.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct HasWalPayload {
    pub payload_hash: ByteString,
    pub payload_size: u32,
}

impl HasWalPayload {
    pub fn from_proto(proto: HasWalPayloadProto) -> Self {
        Self {
            payload_hash: proto.payload_hash,
            payload_size: proto.payload_size,
        }
    }

    pub fn to_proto(self) -> HasWalPayloadProto {
        HasWalPayloadProto {
            payload_hash: self.payload_hash,
            payload_size: self.payload_size,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct ForkChoiceTipRequest {
    pub recovery_intent: Option<RecoveryIntent>,
}

impl ForkChoiceTipRequest {
    pub fn from_proto(proto: ForkChoiceTipRequestProto) -> Self {
        Self {
            recovery_intent: proto.recovery_intent.map(RecoveryIntent::from_proto),
        }
    }

    pub fn to_proto(self) -> ForkChoiceTipRequestProto {
        ForkChoiceTipRequestProto {
            recovery_intent: self.recovery_intent.map(RecoveryIntent::to_proto),
        }
    }
}

/// A validator's request about the last block of its its peers hold: that they
/// commit to it, or, with an empty `anchor_hash`, only that they answer with
/// it.
#[derive(Clone, Debug, PartialEq)]
pub struct RecoveryIntent {
    pub validator: ByteString,
    pub recovery_id: ByteString,
    pub anchor_hash: ByteString,
    pub sig: ByteString,
}

impl RecoveryIntent {
    pub fn from_proto(proto: RecoveryIntentProto) -> Self {
        Self {
            validator: proto.validator,
            recovery_id: proto.recovery_id,
            anchor_hash: proto.anchor_hash,
            sig: proto.sig,
        }
    }

    pub fn to_proto(self) -> RecoveryIntentProto {
        RecoveryIntentProto {
            validator: self.validator,
            recovery_id: self.recovery_id,
            anchor_hash: self.anchor_hash,
            sig: self.sig,
        }
    }
}

/// `validator`'s answer to a recovery intent that names no anchor: the last
/// block of the asking validator it holds, if any.
#[derive(Clone, Debug, PartialEq)]
pub struct RecoveryAnswer {
    pub validator: ByteString,
    pub recovery_id: ByteString,
    pub latest: Option<BlockCommitment>,
    pub sig: ByteString,
}

impl RecoveryAnswer {
    pub fn from_proto(proto: RecoveryAnswerProto) -> Result<Self, String> {
        Ok(Self {
            validator: proto.validator,
            recovery_id: proto.recovery_id,
            latest: proto.latest.map(BlockCommitment::from_proto).transpose()?,
            sig: proto.sig,
        })
    }

    pub fn to_proto(self) -> RecoveryAnswerProto {
        RecoveryAnswerProto {
            validator: self.validator,
            recovery_id: self.recovery_id,
            latest: self.latest.map(|latest| latest.to_proto()),
            sig: self.sig,
        }
    }
}

/// The recovery a restore started for this node's validator key.
#[derive(Clone, Debug, PartialEq)]
pub struct RecoveryState {
    pub recovery_id: ByteString,
    pub anchor_hash: ByteString,
}

impl RecoveryState {
    pub fn from_proto(proto: RecoveryStateProto) -> Self {
        Self {
            recovery_id: proto.recovery_id,
            anchor_hash: proto.anchor_hash,
        }
    }

    pub fn to_proto(&self) -> RecoveryStateProto {
        RecoveryStateProto {
            recovery_id: self.recovery_id.clone(),
            anchor_hash: self.anchor_hash.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ApprovedBlockCandidate {
    pub block: BlockMessage,
    pub required_sigs: i32,
}

impl ApprovedBlockCandidate {
    pub fn from_proto(proto: ApprovedBlockCandidateProto) -> Result<Self, String> {
        Ok(Self {
            block: BlockMessage::from_proto(
                proto
                    .block
                    .ok_or_else(|| "Missing block field".to_string())?,
            )?,
            required_sigs: proto.required_sigs,
        })
    }

    pub fn to_proto(self) -> ApprovedBlockCandidateProto {
        ApprovedBlockCandidateProto {
            block: Some(self.block.to_proto()),
            required_sigs: self.required_sigs,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct UnapprovedBlock {
    pub candidate: ApprovedBlockCandidate,
    pub timestamp: i64,
    pub duration: i64,
}

impl UnapprovedBlock {
    pub fn from_proto(proto: UnapprovedBlockProto) -> Result<Self, String> {
        Ok(Self {
            candidate: ApprovedBlockCandidate::from_proto(
                proto
                    .candidate
                    .ok_or_else(|| "Missing candidate field".to_string())?,
            )?,
            timestamp: proto.timestamp,
            duration: proto.duration,
        })
    }

    pub fn to_proto(self) -> UnapprovedBlockProto {
        UnapprovedBlockProto {
            candidate: Some(self.candidate.to_proto()),
            timestamp: self.timestamp,
            duration: self.duration,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct BlockApproval {
    pub candidate: ApprovedBlockCandidate,
    pub sig: Signature,
}

impl BlockApproval {
    pub fn from_proto(proto: BlockApprovalProto) -> Result<Self, String> {
        Ok(Self {
            candidate: ApprovedBlockCandidate::from_proto(
                proto
                    .candidate
                    .ok_or_else(|| "Missing candidate field".to_string())?,
            )?,
            sig: proto.sig.ok_or_else(|| "Missing sig field".to_string())?,
        })
    }

    pub fn to_proto(self) -> BlockApprovalProto {
        BlockApprovalProto {
            candidate: Some(self.candidate.to_proto()),
            sig: Some(self.sig),
        }
    }
}

/// A block's finalized floor and its own frontier, which the block commits
/// and every validator re-derives.
///
/// Each block is named by hash AND number: the number sizes a restoring
/// node's download window, which it must fix before it holds any block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FinalizedFloor {
    pub floor_hash: ByteString,
    pub floor_number: i64,
    pub frontier_hash: ByteString,
    pub frontier_number: i64,
}

impl FinalizedFloor {
    pub fn from_proto(proto: FinalizedFloorProto) -> Self {
        Self {
            floor_hash: proto.floor_hash,
            floor_number: proto.floor_number,
            frontier_hash: proto.frontier_hash,
            frontier_number: proto.frontier_number,
        }
    }

    pub fn to_proto(self) -> FinalizedFloorProto {
        FinalizedFloorProto {
            floor_hash: self.floor_hash,
            floor_number: self.floor_number,
            frontier_hash: self.frontier_hash,
            frontier_number: self.frontier_number,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ApprovedBlock {
    pub candidate: ApprovedBlockCandidate,
    pub sigs: Vec<Signature>,
    pub anchor_proof: Option<AnchorProof>,
}

impl ApprovedBlock {
    pub fn from_proto(proto: ApprovedBlockProto) -> Result<Self, String> {
        Ok(Self {
            candidate: ApprovedBlockCandidate::from_proto(
                proto
                    .candidate
                    .ok_or_else(|| "Missing candidate field".to_string())?,
            )?,
            sigs: proto.sigs,
            anchor_proof: proto
                .anchor_proof
                .map(AnchorProof::from_proto)
                .transpose()?,
        })
    }

    pub fn to_proto(self) -> ApprovedBlockProto {
        ApprovedBlockProto {
            candidate: Some(self.candidate.to_proto()),
            sigs: self.sigs,
            anchor_proof: self.anchor_proof.as_ref().map(AnchorProof::to_proto),
        }
    }
}

/// Evidence that an approved block after genesis is on the chain whose
/// genesis a joiner pins: genesis, and blocks in which a quorum of the
/// anchor's committee built on it. The handoff records that derive that
/// committee are fetched apart, up to `last_record_epoch`.
#[derive(Clone, Debug, PartialEq)]
pub struct AnchorProof {
    pub genesis: BlockCommitment,
    pub genesis_bonds: Vec<Bond>,
    /// Each path starts at a block its sender signed and ends at the anchor
    /// itself or at one whose parents include it.
    pub witnesses: Vec<Vec<BlockCommitment>>,
    /// One proof per witness, in the same order.
    pub unheard: Vec<Unheard>,
    /// The epoch of the latest handoff record at or below the anchor's floor
    /// epoch; 0 when there is none.
    pub last_record_epoch: i64,
}

impl AnchorProof {
    pub fn from_proto(proto: AnchorProofProto) -> Result<Self, String> {
        let commitments = |protos: Vec<BlockCommitmentProto>| {
            protos
                .into_iter()
                .map(BlockCommitment::from_proto)
                .collect::<Result<Vec<_>, String>>()
        };
        Ok(Self {
            genesis: BlockCommitment::from_proto(
                proto
                    .genesis
                    .ok_or_else(|| "Missing genesis commitment".to_string())?,
            )?,
            genesis_bonds: proto
                .genesis_bonds
                .into_iter()
                .map(Bond::from_proto)
                .collect::<Result<Vec<_>, String>>()?,
            witnesses: proto
                .witnesses
                .into_iter()
                .map(|path| commitments(path.blocks))
                .collect::<Result<Vec<_>, String>>()?,
            unheard: proto
                .unheard
                .into_iter()
                .map(Unheard::from_proto)
                .collect::<Result<Vec<_>, String>>()?,
            last_record_epoch: proto.last_record_epoch,
        })
    }

    pub fn to_proto(&self) -> AnchorProofProto {
        AnchorProofProto {
            genesis: Some(self.genesis.to_proto()),
            genesis_bonds: self
                .genesis_bonds
                .iter()
                .cloned()
                .map(Bond::to_proto)
                .collect(),
            witnesses: self
                .witnesses
                .iter()
                .map(|path| WitnessPathProto {
                    blocks: path.iter().map(BlockCommitment::to_proto).collect(),
                })
                .collect(),
            unheard: self.unheard.iter().map(Unheard::to_proto).collect(),
            last_record_epoch: self.last_record_epoch,
        }
    }
}

/// Asks a peer for the handoff records of epochs above `after_epoch`, up to
/// `up_to_epoch`.
#[derive(Clone, Debug, PartialEq)]
pub struct HandoffRecordsRequest {
    pub after_epoch: i64,
    pub up_to_epoch: i64,
}

impl HandoffRecordsRequest {
    pub fn from_proto(proto: HandoffRecordsRequestProto) -> Self {
        Self {
            after_epoch: proto.after_epoch,
            up_to_epoch: proto.up_to_epoch,
        }
    }

    pub fn to_proto(&self) -> HandoffRecordsRequestProto {
        HandoffRecordsRequestProto {
            after_epoch: self.after_epoch,
            up_to_epoch: self.up_to_epoch,
        }
    }
}

/// A page of handoff records in ascending epoch order.
#[derive(Clone, Debug, PartialEq)]
pub struct HandoffRecordsResponse {
    pub records: Vec<HandoffRecord>,
}

impl HandoffRecordsResponse {
    pub fn from_proto(proto: HandoffRecordsResponseProto) -> Result<Self, String> {
        Ok(Self {
            records: proto
                .records
                .into_iter()
                .map(HandoffRecord::from_proto)
                .collect::<Result<Vec<_>, String>>()?,
        })
    }

    pub fn to_proto(&self) -> HandoffRecordsResponseProto {
        HandoffRecordsResponseProto {
            records: self.records.iter().map(HandoffRecord::to_proto).collect(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct NoApprovedBlockAvailable {
    pub identifier: String,
    pub node_identifier: String,
}

impl NoApprovedBlockAvailable {
    pub fn from_proto(proto: NoApprovedBlockAvailableProto) -> Self {
        Self {
            identifier: proto.identifier,
            node_identifier: proto.node_identifier,
        }
    }

    pub fn to_proto(self) -> NoApprovedBlockAvailableProto {
        NoApprovedBlockAvailableProto {
            identifier: self.identifier,
            node_identifier: self.node_identifier,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ApprovedBlockRequest {
    pub identifier: String,
    pub trim_state: bool,
}

impl ApprovedBlockRequest {
    pub fn from_proto(proto: ApprovedBlockRequestProto) -> Self {
        Self {
            identifier: proto.identifier,
            trim_state: proto.trim_state,
        }
    }

    pub fn to_proto(self) -> ApprovedBlockRequestProto {
        ApprovedBlockRequestProto {
            identifier: self.identifier,
            trim_state: self.trim_state,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct BlockHashMessage {
    pub block_hash: ByteString,
    pub block_creator: ByteString,
}

impl BlockHashMessage {
    pub fn from_proto(proto: BlockHashMessageProto) -> Self {
        Self {
            block_hash: proto.hash,
            block_creator: proto.block_creator,
        }
    }

    pub fn to_proto(self) -> BlockHashMessageProto {
        BlockHashMessageProto {
            hash: self.block_hash,
            block_creator: self.block_creator,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct BlockMessage {
    pub block_hash: ByteString,
    pub header: Header,
    pub body: Body,
    pub justifications: Vec<Justification>,
    pub sender: ByteString,
    pub seq_num: i32,
    pub sig: ByteString,
    pub sig_algorithm: String,
    pub shard_id: String,
    pub extra_bytes: ByteString,
}

impl BlockMessage {
    pub fn from_proto(proto: BlockMessageProto) -> Result<Self, String> {
        Ok(Self {
            block_hash: proto.block_hash,
            header: Header::from_proto(
                proto
                    .header
                    .ok_or_else(|| "Missing header field".to_string())?,
            ),
            body: Body::from_proto(proto.body.ok_or_else(|| "Missing body field".to_string())?)?,
            justifications: proto
                .justifications
                .into_iter()
                .map(|j| Justification::from_proto(j))
                .collect(),
            sender: proto.sender,
            seq_num: proto.seq_num,
            sig: proto.sig,
            sig_algorithm: proto.sig_algorithm,
            shard_id: proto.shard_id,
            extra_bytes: proto.extra_bytes,
        })
    }

    pub fn to_proto(&self) -> BlockMessageProto {
        BlockMessageProto {
            block_hash: self.block_hash.clone(),
            header: Some(self.header.to_proto()),
            body: Some(self.body.to_proto()),
            justifications: self
                .justifications
                .clone()
                .into_iter()
                .map(|j| j.to_proto())
                .collect(),
            sender: self.sender.clone(),
            seq_num: self.seq_num,
            sig: self.sig.clone(),
            sig_algorithm: self.sig_algorithm.clone(),
            shard_id: self.shard_id.clone(),
            extra_bytes: self.extra_bytes.clone(),
        }
    }

    pub fn to_string(self) -> String {
        PrettyPrinter::build_string(CasperMessage::BlockMessage(self), false)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Header {
    pub parents_hash_list: Vec<ByteString>,
    pub timestamp: i64,
    pub version: i64,
    pub extra_bytes: ByteString,
    /// The genesis block hash of the chain the block belongs to; empty in
    /// the genesis block.
    pub chain_id: ByteString,
}

impl Header {
    pub fn from_proto(proto: HeaderProto) -> Self {
        Self {
            parents_hash_list: proto.parents_hash_list,
            timestamp: proto.timestamp,
            version: proto.version,
            extra_bytes: proto.extra_bytes,
            chain_id: proto.chain_id,
        }
    }

    pub fn to_proto(&self) -> HeaderProto {
        HeaderProto {
            parents_hash_list: self.parents_hash_list.clone(),
            timestamp: self.timestamp,
            version: self.version,
            extra_bytes: self.extra_bytes.clone(),
            chain_id: self.chain_id.clone(),
        }
    }
}

/// The fields a block hash commits to, with the deploys reduced to their
/// root, and the block's signature.
#[derive(Debug, Clone, PartialEq)]
pub struct BlockCommitment {
    pub header: Header,
    pub pre_state_hash: ByteString,
    pub post_state_hash: ByteString,
    pub bonds_root: [u8; 32],
    pub justifications_root: [u8; 32],
    pub block_number: i64,
    pub rejected_root: [u8; 32],
    pub applied_from_scope_root: [u8; 32],
    pub statements_root: [u8; 32],
    pub floor: Option<FinalizedFloor>,
    pub merge_base: ByteString,
    pub body_extra_bytes: ByteString,
    pub sender: ByteString,
    pub sig_algorithm: String,
    pub seq_num: i32,
    pub shard_id: String,
    pub extra_bytes: ByteString,
    pub deploys_root: [u8; 32],
    pub sig: ByteString,
}

fn commitment_root(name: &str, bytes: &ByteString) -> Result<[u8; 32], String> {
    bytes
        .as_ref()
        .try_into()
        .map_err(|_| format!("{name} is {} bytes, not 32", bytes.len()))
}

impl BlockCommitment {
    pub fn from_proto(proto: BlockCommitmentProto) -> Result<Self, String> {
        Ok(Self {
            header: Header::from_proto(
                proto
                    .header
                    .ok_or_else(|| "Missing header field".to_string())?,
            ),
            pre_state_hash: proto.pre_state_hash,
            post_state_hash: proto.post_state_hash,
            bonds_root: commitment_root("bonds root", &proto.bonds_root)?,
            justifications_root: commitment_root(
                "justifications root",
                &proto.justifications_root,
            )?,
            block_number: proto.block_number,
            rejected_root: commitment_root("rejected root", &proto.rejected_root)?,
            applied_from_scope_root: commitment_root(
                "applied-from-scope root",
                &proto.applied_from_scope_root,
            )?,
            statements_root: commitment_root("statements root", &proto.statements_root)?,
            floor: proto.floor.map(FinalizedFloor::from_proto),
            merge_base: proto.merge_base,
            body_extra_bytes: proto.body_extra_bytes,
            sender: proto.sender,
            sig_algorithm: proto.sig_algorithm,
            seq_num: proto.seq_num,
            shard_id: proto.shard_id,
            extra_bytes: proto.extra_bytes,
            deploys_root: commitment_root("deploys root", &proto.deploys_root)?,
            sig: proto.sig,
        })
    }

    pub fn to_proto(&self) -> BlockCommitmentProto {
        let root = |bytes: &[u8; 32]| ByteString::copy_from_slice(bytes);
        BlockCommitmentProto {
            header: Some(self.header.to_proto()),
            pre_state_hash: self.pre_state_hash.clone(),
            post_state_hash: self.post_state_hash.clone(),
            bonds_root: root(&self.bonds_root),
            justifications_root: root(&self.justifications_root),
            block_number: self.block_number,
            rejected_root: root(&self.rejected_root),
            applied_from_scope_root: root(&self.applied_from_scope_root),
            statements_root: root(&self.statements_root),
            floor: self.floor.clone().map(FinalizedFloor::to_proto),
            merge_base: self.merge_base.clone(),
            body_extra_bytes: self.body_extra_bytes.clone(),
            sender: self.sender.clone(),
            sig_algorithm: self.sig_algorithm.clone(),
            seq_num: self.seq_num,
            shard_id: self.shard_id.clone(),
            extra_bytes: self.extra_bytes.clone(),
            deploys_root: root(&self.deploys_root),
            sig: self.sig.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RejectedDeploy {
    pub sig: ByteString,
    /// Set by the merge that formed this record when the sig's effect is
    /// present in that merge's own post-state (a kept copy in the same
    /// merge, or already settled in its base): the record discarded a
    /// redundant copy and does not dispute the sig's standing win.
    pub duplicate: bool,
    /// The block that held the copy this record adjudicated — the rejected
    /// chain's source block, recorded by the forming merge.
    pub carrier: ByteString,
}

impl RejectedDeploy {
    pub fn from_proto(proto: RejectedDeployProto) -> Self {
        Self {
            sig: proto.sig,
            duplicate: proto.duplicate,
            carrier: proto.carrier,
        }
    }

    pub fn to_proto(self) -> RejectedDeployProto {
        RejectedDeployProto {
            sig: self.sig,
            duplicate: self.duplicate,
            carrier: self.carrier,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Body {
    pub state: F1r3flyState,
    pub deploys: Vec<ProcessedDeploy>,
    pub rejected_deploys: Vec<RejectedDeploy>,
    pub system_deploys: Vec<ProcessedSystemDeploy>,
    pub extra_bytes: ByteString,
    pub applied_from_scope: Vec<ByteString>,
    pub merge_base: ByteString,
    pub statements: Vec<Statement>,
}

/// A statement the sender makes by signing the block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Statement {
    /// The committee for `epoch`, named by the Merkle root of its bonds.
    CommitteeHandoff {
        epoch: i64,
        committee_root: ByteString,
    },
    /// The last block of `target` the committer held when it first made the
    /// promise (`latest_hash` empty when none), restated while it is live.
    RecoveryCommitment {
        target: ByteString,
        recovery_id: ByteString,
        latest_hash: ByteString,
        latest_seq: i32,
        since_epoch: i64,
    },
    /// The recovering validator continues above `recovered_to` (empty when
    /// none was held), on its committers' quorum.
    Recovery {
        recovery_id: ByteString,
        recovered_to: ByteString,
        unheard: Vec<Unheard>,
    },
    /// The sender's vote on a claim open at the block's floor.
    Vote {
        claim: ClaimId,
        yea: bool,
        /// Carried by a nay on an overflow claim, and by no other vote.
        testimony: Option<OverflowTestimony>,
    },
}

/// The kinds of statement, in the order a block's statements root commits
/// the root of each.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatementKind {
    CommitteeHandoff,
    RecoveryCommitment,
    Recovery,
    Vote,
}

impl StatementKind {
    pub const ALL: [StatementKind; 4] = [
        StatementKind::CommitteeHandoff,
        StatementKind::RecoveryCommitment,
        StatementKind::Recovery,
        StatementKind::Vote,
    ];

    /// Whether slash evidence reads statements of this kind, so that an
    /// evidence link carries them rather than only their root.
    pub fn read_by_evidence(self) -> bool {
        match self {
            StatementKind::RecoveryCommitment | StatementKind::Recovery => true,
            StatementKind::CommitteeHandoff | StatementKind::Vote => false,
        }
    }
}

impl Statement {
    pub fn kind(&self) -> StatementKind {
        match self {
            Statement::CommitteeHandoff { .. } => StatementKind::CommitteeHandoff,
            Statement::RecoveryCommitment { .. } => StatementKind::RecoveryCommitment,
            Statement::Recovery { .. } => StatementKind::Recovery,
            Statement::Vote { .. } => StatementKind::Vote,
        }
    }

    pub fn from_proto(proto: StatementProto) -> Result<Self, String> {
        match proto.statement {
            Some(statement_proto::Statement::CommitteeHandoff(handoff)) => {
                Ok(Statement::CommitteeHandoff {
                    epoch: handoff.epoch,
                    committee_root: handoff.committee_root,
                })
            }
            Some(statement_proto::Statement::RecoveryCommitment(commitment)) => {
                Ok(Statement::RecoveryCommitment {
                    target: commitment.target,
                    recovery_id: commitment.recovery_id,
                    latest_hash: commitment.latest_hash,
                    latest_seq: commitment.latest_seq,
                    since_epoch: commitment.since_epoch,
                })
            }
            Some(statement_proto::Statement::Recovery(recovery)) => Ok(Statement::Recovery {
                recovery_id: recovery.recovery_id,
                recovered_to: recovery.recovered_to,
                unheard: recovery
                    .unheard
                    .into_iter()
                    .map(Unheard::from_proto)
                    .collect::<Result<Vec<_>, String>>()?,
            }),
            Some(statement_proto::Statement::Vote(vote)) => Ok(Statement::Vote {
                claim: ClaimId::from_proto(
                    vote.claim
                        .ok_or_else(|| "Vote without a claim".to_string())?,
                )?,
                yea: vote.yea,
                testimony: vote
                    .testimony
                    .map(OverflowTestimony::from_proto)
                    .transpose()?,
            }),
            None => Err("Statement without a kind".to_string()),
        }
    }

    pub fn to_proto(&self) -> StatementProto {
        match self {
            Statement::CommitteeHandoff {
                epoch,
                committee_root,
            } => StatementProto {
                statement: Some(statement_proto::Statement::CommitteeHandoff(
                    CommitteeHandoffProto {
                        epoch: *epoch,
                        committee_root: committee_root.clone(),
                    },
                )),
            },
            Statement::RecoveryCommitment {
                target,
                recovery_id,
                latest_hash,
                latest_seq,
                since_epoch,
            } => StatementProto {
                statement: Some(statement_proto::Statement::RecoveryCommitment(
                    RecoveryCommitmentProto {
                        target: target.clone(),
                        recovery_id: recovery_id.clone(),
                        latest_hash: latest_hash.clone(),
                        latest_seq: *latest_seq,
                        since_epoch: *since_epoch,
                    },
                )),
            },
            Statement::Recovery {
                recovery_id,
                recovered_to,
                unheard,
            } => StatementProto {
                statement: Some(statement_proto::Statement::Recovery(RecoveryProto {
                    recovery_id: recovery_id.clone(),
                    recovered_to: recovered_to.clone(),
                    unheard: unheard.iter().map(Unheard::to_proto).collect(),
                })),
            },
            Statement::Vote {
                claim,
                yea,
                testimony,
            } => StatementProto {
                statement: Some(statement_proto::Statement::Vote(VoteProto {
                    claim: Some(claim.to_proto()),
                    yea: *yea,
                    testimony: testimony.as_ref().map(OverflowTestimony::to_proto),
                })),
            },
        }
    }
}

impl Body {
    pub fn from_proto(proto: BodyProto) -> Result<Self, String> {
        Ok(Self {
            state: F1r3flyState::from_proto(
                proto
                    .state
                    .ok_or_else(|| "Missing state field".to_string())?,
            )?,
            deploys: proto
                .deploys
                .into_iter()
                .map(|d| ProcessedDeploy::from_proto(d))
                .collect::<Result<Vec<ProcessedDeploy>, String>>()?,
            rejected_deploys: proto
                .rejected_deploys
                .into_iter()
                .map(|r| RejectedDeploy::from_proto(r))
                .collect(),
            system_deploys: proto
                .system_deploys
                .into_iter()
                .map(|s| ProcessedSystemDeploy::from_proto(s))
                .collect::<Result<Vec<ProcessedSystemDeploy>, String>>()?,
            extra_bytes: proto.extra_bytes,
            applied_from_scope: proto.applied_from_scope,
            merge_base: proto.merge_base,
            statements: proto
                .statements
                .into_iter()
                .map(Statement::from_proto)
                .collect::<Result<Vec<Statement>, String>>()?,
        })
    }

    pub fn to_proto(&self) -> BodyProto {
        BodyProto {
            state: Some(self.state.to_proto()),
            deploys: self
                .deploys
                .clone()
                .into_iter()
                .map(|d| d.to_proto())
                .collect(),
            rejected_deploys: self
                .rejected_deploys
                .clone()
                .into_iter()
                .map(|r| r.to_proto())
                .collect(),
            system_deploys: self
                .system_deploys
                .clone()
                .into_iter()
                .map(|s| s.to_proto())
                .collect(),
            extra_bytes: self.extra_bytes.clone(),
            applied_from_scope: self.applied_from_scope.clone(),
            merge_base: self.merge_base.clone(),
            statements: self.statements.iter().map(Statement::to_proto).collect(),
        }
    }
}

#[derive(
    Debug,
    Clone,
    Eq,
    PartialEq,
    serde::Serialize,
    serde::Deserialize,
    Hash
)]
pub struct Justification {
    #[serde(with = "shared::rust::serde_bytes")]
    pub validator: ByteString,
    #[serde(with = "shared::rust::serde_bytes")]
    pub latest_block_hash: ByteString,
}

impl Justification {
    pub fn from_proto(proto: JustificationProto) -> Self {
        Self {
            validator: proto.validator,
            latest_block_hash: proto.latest_block_hash,
        }
    }

    pub fn to_proto(&self) -> JustificationProto {
        JustificationProto {
            validator: self.validator.clone(),
            latest_block_hash: self.latest_block_hash.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct F1r3flyState {
    pub pre_state_hash: ByteString,
    pub post_state_hash: ByteString,
    pub bonds: Vec<Bond>,
    pub block_number: i64,
    /// Absent only in genesis, which is its own floor.
    pub floor: Option<FinalizedFloor>,
}

impl F1r3flyState {
    pub fn from_proto(proto: RChainStateProto) -> Result<Self, String> {
        Ok(Self {
            pre_state_hash: proto.pre_state_hash,
            post_state_hash: proto.post_state_hash,
            bonds: proto
                .bonds
                .into_iter()
                .map(|b| Bond::from_proto(b))
                .collect::<Result<Vec<_>, _>>()?,
            block_number: proto.block_number,
            floor: proto.floor.map(FinalizedFloor::from_proto),
        })
    }

    pub fn to_proto(&self) -> RChainStateProto {
        RChainStateProto {
            pre_state_hash: self.pre_state_hash.clone(),
            post_state_hash: self.post_state_hash.clone(),
            bonds: self
                .bonds
                .clone()
                .into_iter()
                .map(|b| Bond::to_proto(b))
                .collect(),
            block_number: self.block_number,
            floor: self.floor.clone().map(FinalizedFloor::to_proto),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProcessedDeploy {
    pub deploy: Signed<DeployData>,
    pub cost: PCost,
    pub deploy_log: Vec<Event>,
    pub user_log: Range<usize>,
    pub is_failed: bool,
    pub system_deploy_error: Option<String>,
}

impl ProcessedDeploy {
    pub fn refund_amount(&self) -> BigInt {
        (BigInt::from(self.deploy.data.phlo_limit) - BigInt::from(self.cost.cost))
            .max(BigInt::from(0))
            * self.deploy.data.phlo_price.as_bigint()
    }

    pub fn empty(deploy: Signed<DeployData>) -> Self {
        Self {
            deploy,
            cost: PCost { cost: 0 },
            deploy_log: Vec::new(),
            user_log: 0..0,
            is_failed: false,
            system_deploy_error: None,
        }
    }

    pub fn to_deploy_info(self) -> DeployInfo {
        DeployInfo {
            deployer: PrettyPrinter::build_string_no_limit(&self.deploy.pk.bytes),
            term: self.deploy.data.term.clone(),
            timestamp: self.deploy.data.time_stamp,
            sig: PrettyPrinter::build_string_no_limit(&self.deploy.sig),
            sig_algorithm: self.deploy.sig_algorithm.name(),
            phlo_price: self.deploy.data.phlo_price.to_string(),
            phlo_limit: self.deploy.data.phlo_limit,
            valid_after_block_number: self.deploy.data.valid_after_block_number,
            cost: self.cost.cost,
            errored: self.is_failed,
            system_deploy_error: self.system_deploy_error.unwrap_or_default(),
            transfers: Vec::new(),
            transfers_available: false,
            parameters: self
                .deploy
                .data
                .parameters
                .iter()
                .map(|p| p.to_proto())
                .collect(),
        }
    }

    pub fn from_proto(proto: ProcessedDeployProto) -> Result<Self, String> {
        let deploy_log = proto
            .deploy_log
            .into_iter()
            .map(|e| Event::from_proto(e))
            .collect::<Result<Vec<Event>, String>>()?;
        let user_log = proto.user_log_start as usize..proto.user_log_end as usize;
        if user_log.start > user_log.end || user_log.end > deploy_log.len() {
            return Err(format!(
                "user log {}..{} is not a range of the {} logged events",
                user_log.start,
                user_log.end,
                deploy_log.len()
            ));
        }
        Ok(Self {
            deploy: DeployData::from_proto(
                proto
                    .deploy
                    .ok_or_else(|| "Missing deploy field".to_string())?,
            )?,
            cost: proto.cost.ok_or_else(|| "Missing cost field".to_string())?,
            deploy_log,
            user_log,
            is_failed: proto.errored,
            system_deploy_error: {
                if proto.system_deploy_error.is_empty() {
                    None
                } else {
                    Some(proto.system_deploy_error)
                }
            },
        })
    }

    pub fn to_proto(self) -> ProcessedDeployProto {
        ProcessedDeployProto {
            deploy: Some(DeployData::to_proto(self.deploy)),
            cost: Some(self.cost),
            deploy_log: self.deploy_log.into_iter().map(|e| e.to_proto()).collect(),
            errored: self.is_failed,
            system_deploy_error: self.system_deploy_error.unwrap_or_default(),
            user_log_start: u32::try_from(self.user_log.start)
                .expect("a deploy log holds fewer than 2^32 events"),
            user_log_end: u32::try_from(self.user_log.end)
                .expect("a deploy log holds fewer than 2^32 events"),
        }
    }
}

/// Two blocks one sender signed at one sequence number, each with the
/// previous block it names and its recovery statements: proof of an
/// equivocation that needs nothing else to check.
#[derive(Debug, Clone, PartialEq)]
pub struct EquivocationEvidence {
    pub first: BlockCommitment,
    pub second: BlockCommitment,
    pub first_link: EvidenceLink,
    pub second_link: EvidenceLink,
}

/// What a slash proves its offender did.
#[derive(Debug, Clone, PartialEq)]
pub enum SlashEvidence {
    Equivocation(EquivocationEvidence),
    LyingCommitment(Box<LyingCommitmentEvidence>),
    DishonestVote(Box<DishonestVoteEvidence>),
}

impl SlashEvidence {
    /// The offender's block the slash cites.
    pub fn cited(&self) -> &BlockCommitment {
        match self {
            Self::Equivocation(evidence) => &evidence.first,
            Self::LyingCommitment(evidence) => &evidence.block.block,
            Self::DishonestVote(evidence) => &evidence.vote_block,
        }
    }
}

/// A nay on an overflow claim that the voter's own validated history
/// contradicts: the block carrying it, and the claim. A judge reads the rest
/// from the blocks it holds.
#[derive(Debug, Clone, PartialEq)]
pub struct DishonestVoteEvidence {
    pub vote_block: BlockCommitment,
    pub claim: ClaimId,
}

impl DishonestVoteEvidence {
    pub fn from_proto(proto: DishonestVoteEvidenceProto) -> Result<Self, String> {
        Ok(Self {
            vote_block: BlockCommitment::from_proto(
                proto
                    .vote_block
                    .ok_or("dishonest-vote evidence has no vote block")?,
            )?,
            claim: ClaimId::from_proto(proto.claim.ok_or("dishonest-vote evidence has no claim")?)?,
        })
    }

    pub fn to_proto(&self) -> DishonestVoteEvidenceProto {
        DishonestVoteEvidenceProto {
            vote_block: Some(self.vote_block.to_proto()),
            claim: Some(self.claim.to_proto()),
        }
    }
}

/// A block with its link: the entry naming its sender's previous block and its
/// recovery statements.
#[derive(Debug, Clone, PartialEq)]
pub struct LinkedBlock {
    pub block: BlockCommitment,
    pub link: EvidenceLink,
}

impl LinkedBlock {
    pub fn from_proto(proto: LinkedBlockProto) -> Result<Self, String> {
        Ok(Self {
            block: BlockCommitment::from_proto(proto.block.ok_or("a linked block has no block")?)?,
            link: EvidenceLink::from_proto(proto.link.ok_or("a linked block has no link")?)?,
        })
    }

    pub fn to_proto(&self) -> LinkedBlockProto {
        LinkedBlockProto {
            block: Some(self.block.to_proto()),
            link: Some(self.link.to_proto()),
        }
    }
}

/// What contradicts a recovery commitment: the committer's previous block's
/// entry naming a later block of the target, or the parent path from the
/// committing block's floor down to that later block.
#[derive(Debug, Clone, PartialEq)]
pub enum Contradiction {
    Cited(JustificationEntry),
    Finalized(Vec<BlockCommitment>),
}

/// A block whose new recovery commitment names a block of its target below a
/// later block on the target's chain that the committer's own blocks show it
/// had: `above` runs from that later block, `named` from the committed one,
/// each down its sender's previous blocks to where the two meet.
#[derive(Debug, Clone, PartialEq)]
pub struct LyingCommitmentEvidence {
    pub block: LinkedBlock,
    pub previous: Option<LinkedBlock>,
    pub contradiction: Contradiction,
    pub above: Vec<LinkedBlock>,
    pub named: Vec<LinkedBlock>,
}

impl LyingCommitmentEvidence {
    pub fn from_proto(proto: LyingCommitmentEvidenceProto) -> Result<Self, String> {
        let linked = |blocks: Vec<LinkedBlockProto>| {
            blocks
                .into_iter()
                .map(LinkedBlock::from_proto)
                .collect::<Result<Vec<_>, String>>()
        };
        Ok(Self {
            block: LinkedBlock::from_proto(proto.block.ok_or("a lie names no block")?)?,
            previous: proto.previous.map(LinkedBlock::from_proto).transpose()?,
            contradiction: match proto.cited {
                Some(entry) => Contradiction::Cited(JustificationEntry::from_proto(entry)?),
                None => Contradiction::Finalized(
                    proto
                        .floor_path
                        .into_iter()
                        .map(BlockCommitment::from_proto)
                        .collect::<Result<Vec<_>, String>>()?,
                ),
            },
            above: linked(proto.above)?,
            named: linked(proto.named)?,
        })
    }

    pub fn to_proto(&self) -> LyingCommitmentEvidenceProto {
        let (cited, floor_path) = match &self.contradiction {
            Contradiction::Cited(entry) => (Some(entry.to_proto()), Vec::new()),
            Contradiction::Finalized(path) => {
                (None, path.iter().map(BlockCommitment::to_proto).collect())
            }
        };
        LyingCommitmentEvidenceProto {
            block: Some(self.block.to_proto()),
            previous: self.previous.as_ref().map(LinkedBlock::to_proto),
            cited,
            floor_path,
            above: self.above.iter().map(LinkedBlock::to_proto).collect(),
            named: self.named.iter().map(LinkedBlock::to_proto).collect(),
        }
    }
}

/// The entry of a block's justifications that names its sender's previous
/// block, proven under the `justification_count` entries of
/// `justifications_tree`; every statement the block carries of the kinds
/// slash evidence reads; and the root of each other kind, in kind order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvidenceLink {
    pub justification_count: u32,
    pub justifications_tree: [u8; 32],
    pub previous: JustificationEntry,
    pub statements: Vec<Statement>,
    pub withheld_roots: Vec<[u8; 32]>,
}

impl EvidenceLink {
    pub fn from_proto(proto: EvidenceLinkProto) -> Result<Self, String> {
        Ok(Self {
            justification_count: proto.justification_count,
            justifications_tree: commitment_root("justificationsTree", &proto.justifications_tree)?,
            previous: JustificationEntry::from_proto(
                proto
                    .previous
                    .ok_or("an evidence link has no previous block entry")?,
            )?,
            statements: proto
                .statements
                .into_iter()
                .map(Statement::from_proto)
                .collect::<Result<Vec<_>, String>>()?,
            withheld_roots: roots_from_proto("withheldRoots", &proto.withheld_roots)?,
        })
    }

    pub fn to_proto(&self) -> EvidenceLinkProto {
        EvidenceLinkProto {
            justification_count: self.justification_count,
            justifications_tree: self.justifications_tree.to_vec().into(),
            previous: Some(self.previous.to_proto()),
            statements: self.statements.iter().map(Statement::to_proto).collect(),
            withheld_roots: roots_to_proto(&self.withheld_roots),
        }
    }
}

fn roots_from_proto(name: &str, roots: &[ByteString]) -> Result<Vec<[u8; 32]>, String> {
    roots
        .iter()
        .map(|root| commitment_root(name, root))
        .collect()
}

fn roots_to_proto(roots: &[[u8; 32]]) -> Vec<ByteString> {
    roots.iter().map(|root| root.to_vec().into()).collect()
}

/// The proof that a block's statements root commits one statement: its place
/// among the statements of its kind, and the root of every kind, in kind
/// order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatementProof {
    pub within: crypto::rust::hash::merkle::MerkleProof,
    pub kind_roots: Vec<[u8; 32]>,
}

impl StatementProof {
    fn from_proto(proto: &StatementProofProto) -> Result<Self, String> {
        Ok(Self {
            within: merkle_proof_from_proto(proto.index, &proto.path)?,
            kind_roots: roots_from_proto("kindRoots", &proto.kind_roots)?,
        })
    }

    fn to_proto(&self) -> StatementProofProto {
        StatementProofProto {
            index: self.within.index,
            path: merkle_path_to_proto(&self.within),
            kind_roots: roots_to_proto(&self.kind_roots),
        }
    }
}

/// The committee for `epoch`, and the blocks in which a quorum of the
/// committee before it handed it off, each with the proof that its
/// statements carry the handoff.
#[derive(Debug, Clone, PartialEq)]
pub struct HandoffRecord {
    pub epoch: i64,
    pub committee: Vec<Bond>,
    pub commitments: Vec<BlockCommitment>,
    pub unheard: Vec<Unheard>,
    pub handoff_proofs: Vec<StatementProof>,
}

fn merkle_proof_from_proto(
    index: u32,
    path: &[MerkleStepProto],
) -> Result<crypto::rust::hash::merkle::MerkleProof, String> {
    Ok(crypto::rust::hash::merkle::MerkleProof {
        index,
        siblings: path
            .iter()
            .map(|step| {
                Ok((
                    commitment_root("sibling", &step.sibling)?,
                    step.sibling_is_right,
                ))
            })
            .collect::<Result<Vec<_>, String>>()?,
    })
}

fn merkle_path_to_proto(proof: &crypto::rust::hash::merkle::MerkleProof) -> Vec<MerkleStepProto> {
    proof
        .siblings
        .iter()
        .map(|(sibling, sibling_is_right)| MerkleStepProto {
            sibling: sibling.to_vec().into(),
            sibling_is_right: *sibling_is_right,
        })
        .collect()
}

impl HandoffRecord {
    pub fn from_proto(proto: HandoffRecordProto) -> Result<Self, String> {
        Ok(Self {
            epoch: proto.epoch,
            committee: proto
                .committee
                .into_iter()
                .map(Bond::from_proto)
                .collect::<Result<Vec<_>, String>>()?,
            commitments: proto
                .commitments
                .into_iter()
                .map(BlockCommitment::from_proto)
                .collect::<Result<Vec<_>, String>>()?,
            unheard: proto
                .unheard
                .into_iter()
                .map(Unheard::from_proto)
                .collect::<Result<Vec<_>, String>>()?,
            handoff_proofs: proto
                .handoff_proofs
                .iter()
                .map(StatementProof::from_proto)
                .collect::<Result<Vec<_>, String>>()?,
        })
    }

    pub fn to_proto(&self) -> HandoffRecordProto {
        HandoffRecordProto {
            epoch: self.epoch,
            committee: self.committee.iter().cloned().map(Bond::to_proto).collect(),
            commitments: self
                .commitments
                .iter()
                .map(BlockCommitment::to_proto)
                .collect(),
            unheard: self.unheard.iter().map(Unheard::to_proto).collect(),
            handoff_proofs: self
                .handoff_proofs
                .iter()
                .map(StatementProof::to_proto)
                .collect(),
        }
    }
}

/// A member of the committee before that no signer of a handoff record had
/// heard from: one proof per commitment, in the record's order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unheard {
    pub validator: ByteString,
    pub proofs: Vec<UnheardProof>,
}

impl Unheard {
    pub fn from_proto(proto: UnheardProto) -> Result<Self, String> {
        Ok(Self {
            validator: proto.validator,
            proofs: proto
                .proofs
                .into_iter()
                .map(UnheardProof::from_proto)
                .collect::<Result<Vec<_>, String>>()?,
        })
    }

    pub fn to_proto(&self) -> UnheardProto {
        UnheardProto {
            validator: self.validator.clone(),
            proofs: self.proofs.iter().map(UnheardProof::to_proto).collect(),
        }
    }
}

/// From one block's justifications, which its justifications root commits as
/// `justification_count` entries sorted by validator under
/// `justifications_tree`: either `below` is the validator's own entry, naming
/// the genesis block, or `below` and `above` are neighbouring entries that
/// leave no place for it (one of them absent at either end).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnheardProof {
    pub justification_count: u32,
    pub justifications_tree: [u8; 32],
    pub below: Option<JustificationEntry>,
    pub above: Option<JustificationEntry>,
}

impl UnheardProof {
    pub fn from_proto(proto: UnheardProofProto) -> Result<Self, String> {
        Ok(Self {
            justification_count: proto.justification_count,
            justifications_tree: commitment_root("justificationsTree", &proto.justifications_tree)?,
            below: proto
                .below
                .map(JustificationEntry::from_proto)
                .transpose()?,
            above: proto
                .above
                .map(JustificationEntry::from_proto)
                .transpose()?,
        })
    }

    pub fn to_proto(&self) -> UnheardProofProto {
        UnheardProofProto {
            justification_count: self.justification_count,
            justifications_tree: self.justifications_tree.to_vec().into(),
            below: self.below.as_ref().map(JustificationEntry::to_proto),
            above: self.above.as_ref().map(JustificationEntry::to_proto),
        }
    }
}

/// One justification of a block with its position among the sorted entries
/// and the path that proves it there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JustificationEntry {
    pub justification: Justification,
    pub proof: crypto::rust::hash::merkle::MerkleProof,
}

impl JustificationEntry {
    pub fn from_proto(proto: JustificationEntryProto) -> Result<Self, String> {
        Ok(Self {
            justification: Justification::from_proto(
                proto
                    .justification
                    .ok_or("a justification entry has no justification")?,
            ),
            proof: merkle_proof_from_proto(proto.index, &proto.path)?,
        })
    }

    pub fn to_proto(&self) -> JustificationEntryProto {
        JustificationEntryProto {
            justification: Some(self.justification.to_proto()),
            index: self.proof.index,
            path: merkle_path_to_proto(&self.proof),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum SystemDeployData {
    Slash {
        evidence: Box<SlashEvidence>,
        issuer_public_key: PublicKey,
    },
    CloseBlockSystemDeployData {
        handoff_record: Option<HandoffRecord>,
    },
    /// The claims whose tally crossed at the block's floor, the ejected
    /// validators whose grace that floor has passed, and the claims whose
    /// deadline that floor has reached undecided.
    ResolveClaims {
        resolutions: Vec<ClaimResolution>,
        grace_expiries: Vec<ByteString>,
        expiries: Vec<ClaimId>,
        floor_hash: ByteString,
        floor_number: i64,
    },
    /// The votes the block carries, each a claim and whether it backs it.
    RecordVotes {
        votes: Vec<(ClaimId, bool)>,
    },
    Empty,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ClaimOutcome {
    Pass,
    Fail,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimResolution {
    pub claim: ClaimId,
    pub outcome: ClaimOutcome,
    /// For a passed ejection, and only for one: the target's last block at
    /// the floor the ejection passed at, empty when the floor holds none.
    /// Its freeze covers the target's own blocks off the chain below it.
    pub from_hash: Option<ByteString>,
}

impl ClaimResolution {
    /// Whether this resolution must carry `from_hash`.
    pub fn freezes_target(&self) -> bool {
        self.claim.family == ClaimFamily::Eject && self.outcome == ClaimOutcome::Pass
    }

    fn from_proto(proto: ClaimResolutionProto) -> Result<Self, String> {
        let outcome = match ClaimOutcomeProto::try_from(proto.outcome) {
            Ok(ClaimOutcomeProto::ClaimOutcomePass) => ClaimOutcome::Pass,
            Ok(ClaimOutcomeProto::ClaimOutcomeFail) => ClaimOutcome::Fail,
            Ok(ClaimOutcomeProto::ClaimOutcomeUnspecified) | Err(_) => {
                return Err(format!("Unknown claim outcome {}", proto.outcome))
            }
        };
        let resolution = Self {
            claim: ClaimId::from_proto(
                proto
                    .claim
                    .ok_or_else(|| "A claim resolution names no claim".to_string())?,
            )?,
            outcome,
            from_hash: proto.from_hash.map(|start| start.hash),
        };
        if resolution.freezes_target() != resolution.from_hash.is_some() {
            return Err(format!(
                "a claim resolution carries a freeze start exactly when it passes an \
                 ejection: {resolution:?}"
            ));
        }
        Ok(resolution)
    }

    fn to_proto(&self) -> ClaimResolutionProto {
        let outcome = match self.outcome {
            ClaimOutcome::Pass => ClaimOutcomeProto::ClaimOutcomePass,
            ClaimOutcome::Fail => ClaimOutcomeProto::ClaimOutcomeFail,
        };
        ClaimResolutionProto {
            claim: Some(self.claim.to_proto()),
            outcome: outcome as i32,
            from_hash: self.from_hash.clone().map(|hash| FreezeStartProto { hash }),
        }
    }
}

impl SystemDeployData {
    pub fn create_slash(evidence: SlashEvidence, issuer_public_key: PublicKey) -> Self {
        Self::Slash {
            evidence: Box::new(evidence),
            issuer_public_key,
        }
    }

    pub fn create_close(handoff_record: Option<HandoffRecord>) -> Self {
        Self::CloseBlockSystemDeployData { handoff_record }
    }

    pub fn from_proto(proto: SystemDeployDataProto) -> Result<Self, String> {
        match proto
            .system_deploy
            .ok_or_else(|| "Missing system deploy field".to_string())?
        {
            system_deploy_data_proto::SystemDeploy::SlashSystemDeploy(slash) => {
                let commitment = |proto: Option<BlockCommitmentProto>| {
                    BlockCommitment::from_proto(
                        proto.ok_or_else(|| "Missing slash evidence commitment".to_string())?,
                    )
                };
                let link = |proto: Option<EvidenceLinkProto>| {
                    EvidenceLink::from_proto(
                        proto.ok_or_else(|| "Missing slash evidence link".to_string())?,
                    )
                };
                let pair = [
                    slash.first.is_some(),
                    slash.second.is_some(),
                    slash.first_link.is_some(),
                    slash.second_link.is_some(),
                ]
                .contains(&true);
                let evidence = match (slash.lie, slash.dishonest_vote) {
                    (None, None) => SlashEvidence::Equivocation(EquivocationEvidence {
                        first: commitment(slash.first)?,
                        second: commitment(slash.second)?,
                        first_link: link(slash.first_link)?,
                        second_link: link(slash.second_link)?,
                    }),
                    (Some(lie), None) if !pair => SlashEvidence::LyingCommitment(Box::new(
                        LyingCommitmentEvidence::from_proto(lie)?,
                    )),
                    (None, Some(vote)) if !pair => SlashEvidence::DishonestVote(Box::new(
                        DishonestVoteEvidence::from_proto(vote)?,
                    )),
                    _ => return Err("A slash carries more than one kind of evidence".to_string()),
                };
                Ok(Self::Slash {
                    evidence: Box::new(evidence),
                    issuer_public_key: PublicKey::from_bytes(&slash.issuer_public_key),
                })
            }
            system_deploy_data_proto::SystemDeploy::CloseBlockSystemDeploy(close) => {
                Ok(Self::CloseBlockSystemDeployData {
                    handoff_record: close
                        .handoff_record
                        .map(HandoffRecord::from_proto)
                        .transpose()?,
                })
            }
            system_deploy_data_proto::SystemDeploy::ResolveClaimsSystemDeploy(resolve) => {
                Ok(Self::ResolveClaims {
                    resolutions: resolve
                        .resolutions
                        .into_iter()
                        .map(ClaimResolution::from_proto)
                        .collect::<Result<Vec<_>, String>>()?,
                    grace_expiries: resolve.grace_expiries,
                    expiries: resolve
                        .expiries
                        .into_iter()
                        .map(ClaimId::from_proto)
                        .collect::<Result<Vec<_>, String>>()?,
                    floor_hash: resolve.floor_hash,
                    floor_number: resolve.floor_number,
                })
            }
            system_deploy_data_proto::SystemDeploy::RecordVotesSystemDeploy(record) => {
                Ok(Self::RecordVotes {
                    votes: record
                        .votes
                        .into_iter()
                        .map(|vote| {
                            Ok((
                                ClaimId::from_proto(vote.claim.ok_or_else(|| {
                                    "A recorded vote names no claim".to_string()
                                })?)?,
                                vote.yea,
                            ))
                        })
                        .collect::<Result<Vec<_>, String>>()?,
                })
            }
        }
    }

    pub fn to_proto(sdd: SystemDeployData) -> SystemDeployDataProto {
        match sdd {
            Self::Slash {
                evidence,
                issuer_public_key,
            } => SystemDeployDataProto {
                system_deploy: Some(SystemDeploy::SlashSystemDeploy(match *evidence {
                    SlashEvidence::Equivocation(evidence) => SlashSystemDeployDataProto {
                        issuer_public_key: issuer_public_key.bytes.into(),
                        first: Some(evidence.first.to_proto()),
                        second: Some(evidence.second.to_proto()),
                        first_link: Some(evidence.first_link.to_proto()),
                        second_link: Some(evidence.second_link.to_proto()),
                        lie: None,
                        dishonest_vote: None,
                    },
                    SlashEvidence::LyingCommitment(lie) => SlashSystemDeployDataProto {
                        issuer_public_key: issuer_public_key.bytes.into(),
                        first: None,
                        second: None,
                        first_link: None,
                        second_link: None,
                        lie: Some(lie.to_proto()),
                        dishonest_vote: None,
                    },
                    SlashEvidence::DishonestVote(vote) => SlashSystemDeployDataProto {
                        issuer_public_key: issuer_public_key.bytes.into(),
                        first: None,
                        second: None,
                        first_link: None,
                        second_link: None,
                        lie: None,
                        dishonest_vote: Some(vote.to_proto()),
                    },
                })),
            },
            Self::CloseBlockSystemDeployData { handoff_record } => SystemDeployDataProto {
                system_deploy: Some(SystemDeploy::CloseBlockSystemDeploy(
                    CloseBlockSystemDeployDataProto {
                        handoff_record: handoff_record.as_ref().map(HandoffRecord::to_proto),
                    },
                )),
            },
            Self::ResolveClaims {
                resolutions,
                grace_expiries,
                expiries,
                floor_hash,
                floor_number,
            } => SystemDeployDataProto {
                system_deploy: Some(SystemDeploy::ResolveClaimsSystemDeploy(
                    ResolveClaimsSystemDeployDataProto {
                        resolutions: resolutions.iter().map(ClaimResolution::to_proto).collect(),
                        grace_expiries,
                        expiries: expiries.iter().map(ClaimId::to_proto).collect(),
                        floor_hash,
                        floor_number,
                    },
                )),
            },
            Self::RecordVotes { votes } => SystemDeployDataProto {
                system_deploy: Some(SystemDeploy::RecordVotesSystemDeploy(
                    RecordVotesSystemDeployDataProto {
                        votes: votes
                            .iter()
                            .map(|(claim, yea)| RecordedVoteProto {
                                claim: Some(claim.to_proto()),
                                yea: *yea,
                            })
                            .collect(),
                    },
                )),
            },
            Self::Empty => SystemDeployDataProto {
                system_deploy: None,
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ProcessedSystemDeploy {
    Succeeded {
        event_list: Vec<Event>,
        system_deploy: SystemDeployData,
    },
    Failed {
        event_list: Vec<Event>,
        error_msg: String,
    },
}

impl ProcessedSystemDeploy {
    pub fn failed(self) -> bool { matches!(self, ProcessedSystemDeploy::Failed { .. }) }

    pub fn fold<A, F, G>(self, if_succeeded: F, if_failed: G) -> A
    where
        F: Fn(Vec<Event>) -> A,
        G: Fn(Vec<Event>, String) -> A,
    {
        match self {
            ProcessedSystemDeploy::Succeeded { event_list, .. } => if_succeeded(event_list),
            ProcessedSystemDeploy::Failed {
                event_list,
                error_msg,
            } => if_failed(event_list, error_msg),
        }
    }

    pub fn from_proto(psd: ProcessedSystemDeployProto) -> Result<Self, String> {
        let deploy_log: Result<Vec<Event>, String> =
            psd.deploy_log.into_iter().map(Event::from_proto).collect();

        match deploy_log {
            Ok(deploy_log) => {
                if psd.error_msg.is_empty() {
                    Ok(ProcessedSystemDeploy::Succeeded {
                        event_list: deploy_log,
                        system_deploy: SystemDeployData::from_proto(
                            psd.system_deploy
                                .ok_or_else(|| "Missing system deploy field".to_string())?,
                        )?,
                    })
                } else {
                    Ok(ProcessedSystemDeploy::Failed {
                        event_list: deploy_log,
                        error_msg: psd.error_msg,
                    })
                }
            }
            Err(err) => Err(err),
        }
    }

    pub fn to_proto(self) -> ProcessedSystemDeployProto {
        match self {
            ProcessedSystemDeploy::Succeeded {
                event_list,
                system_deploy,
            } => ProcessedSystemDeployProto {
                system_deploy: Some(SystemDeployData::to_proto(system_deploy)),
                deploy_log: event_list
                    .into_iter()
                    .map(|arg0: Event| Event::to_proto(&arg0))
                    .collect(),
                error_msg: "".to_string(),
            },
            ProcessedSystemDeploy::Failed {
                event_list,
                error_msg,
            } => ProcessedSystemDeployProto {
                system_deploy: None,
                deploy_log: event_list
                    .into_iter()
                    .map(|arg0: Event| Event::to_proto(&arg0))
                    .collect(),
                error_msg,
            },
        }
    }
}

#[derive(
    Clone,
    Debug,
    PartialEq,
    serde::Serialize,
    serde::Deserialize,
    Eq,
    Hash,
    utoipa::ToSchema
)]
pub struct DeployData {
    pub term: String,
    #[serde(rename = "timestamp")]
    pub time_stamp: i64,
    #[serde(rename = "phloPrice")]
    #[schema(value_type = String)]
    pub phlo_price: TokenAmount,
    #[serde(rename = "phloLimit")]
    pub phlo_limit: i64,
    #[serde(rename = "validAfterBlockNumber")]
    pub valid_after_block_number: i64,
    #[serde(rename = "shardId")]
    pub shard_id: String,
    /// Optional millisecond timestamp after which deploy is invalid (None = no expiration)
    pub expiration_timestamp: Option<i64>,
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "crate::rust::deploy_parameters::deserialize_parameters"
    )]
    pub parameters: Vec<crate::rust::deploy_parameters::DeployParameter>,
}

impl ToMessage for DeployData {
    type Type = DeployDataProto;
    fn to_message(&self) -> Self::Type { DeployData::_to_proto(self.clone()) }
}

impl DeployData {
    pub fn total_phlo_charge(&self) -> BigInt { self.phlo_limit * self.phlo_price.as_bigint() }

    pub fn validate_amounts(&self) -> Result<(), String> {
        if self.phlo_limit < 0 {
            return Err("Phlo limit must be non-negative".into());
        }
        TokenAmount::new(self.total_phlo_charge())
            .map(|_| ())
            .map_err(|error| format!("maximum phlo charge: {error}"))
    }

    /// Returns true if this deploy has a time-based expiration set
    pub fn has_expiration(&self) -> bool {
        self.expiration_timestamp
            .map(|exp| exp > 0)
            .unwrap_or(false)
    }

    /// Returns true if this deploy has expired at the given time
    pub fn is_expired_at(&self, current_time_millis: i64) -> bool {
        self.expiration_timestamp
            .map(|exp| current_time_millis > exp)
            .unwrap_or(false)
    }

    pub fn encode(a: DeployData) -> ByteVector { DeployData::_to_proto(a).encode_to_vec() }

    pub fn decode(a: ByteVector) -> Result<DeployData, String> {
        let proto = DeployDataProto::decode(&a[..])
            .map_err(|e| format!("Failed to decode DeployData: {}", e))?;
        DeployData::_from_proto(proto)
    }

    fn _from_proto(proto: DeployDataProto) -> Result<Self, String> {
        let parameters = crate::rust::deploy_parameters::parameters_from_proto(proto.parameters)
            .map_err(|error| error.to_string())?;
        let data = Self {
            term: proto.term,
            time_stamp: proto.timestamp,
            phlo_price: TokenAmount::from_wire(&proto.phlo_price)?,
            phlo_limit: proto.phlo_limit,
            valid_after_block_number: proto.valid_after_block_number,
            shard_id: proto.shard_id,
            // 0 in protobuf means not set, convert to None
            expiration_timestamp: if proto.expiration_timestamp == 0 {
                None
            } else {
                Some(proto.expiration_timestamp)
            },
            parameters,
        };
        data.validate_amounts()?;
        Ok(data)
    }

    pub fn from_proto(proto: DeployDataProto) -> Result<Signed<DeployData>, String> {
        let unverified = DeployData::from_proto_unverified(proto)?;
        Signed::from_signed_data(
            unverified.data,
            unverified.pk,
            unverified.sig,
            unverified.sig_algorithm,
        )
        .ok_or_else(|| "Invalid signature".to_string())
    }

    /// Decodes a deploy without verifying its signature.
    /// Before use, verify the signature unless the stored record already
    /// passed a signature check.
    /// The deploy store and rejected deploy buffer check signatures in `encode`.
    /// [`DeployData::from_proto`] calls this decoder and then verifies the signature.
    /// Use [`DeployData::from_proto`] for network data and other untrusted input.
    pub fn from_proto_unverified(proto: DeployDataProto) -> Result<Signed<DeployData>, String> {
        let sig_algorithm = SignaturesAlgFactory::apply(&proto.sig_algorithm)
            .ok_or_else(|| format!("Unknown signature algorithm: {}", proto.sig_algorithm))?;
        let sig = proto.sig.clone();
        let pk = PublicKey::from_bytes(&proto.deployer);
        Ok(Signed {
            data: DeployData::_from_proto(proto)?,
            pk,
            sig,
            sig_algorithm,
        })
    }

    fn _to_proto(dd: DeployData) -> DeployDataProto {
        DeployDataProto {
            term: dd.term,
            timestamp: dd.time_stamp,
            phlo_price: dd.phlo_price.to_wire().to_vec().into(),
            phlo_limit: dd.phlo_limit,
            valid_after_block_number: dd.valid_after_block_number,
            shard_id: dd.shard_id,
            // Only include expirationTimestamp if set to maintain backward compatibility
            expiration_timestamp: dd.expiration_timestamp.unwrap_or(0),
            parameters: dd
                .parameters
                .iter()
                .map(|parameter| parameter.to_proto())
                .collect(),
            ..Default::default()
        }
    }

    pub fn to_proto(dd: Signed<DeployData>) -> DeployDataProto { Self::to_proto_ref(&dd) }

    pub fn to_proto_ref(dd: &Signed<DeployData>) -> DeployDataProto {
        DeployDataProto {
            term: dd.data.term.clone(),
            timestamp: dd.data.time_stamp,
            phlo_price: dd.data.phlo_price.to_wire().to_vec().into(),
            phlo_limit: dd.data.phlo_limit,
            valid_after_block_number: dd.data.valid_after_block_number,
            shard_id: dd.data.shard_id.clone(),
            deployer: dd.pk.bytes.clone().into(),
            sig: dd.sig.clone().into(),
            sig_algorithm: dd.sig_algorithm.name(),
            // Only include expirationTimestamp if set to maintain backward compatibility
            expiration_timestamp: dd.data.expiration_timestamp.unwrap_or(0),
            parameters: dd
                .data
                .parameters
                .iter()
                .map(|parameter| parameter.to_proto())
                .collect(),
            ..Default::default()
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Peek {
    pub channel_index: i32,
}

impl Peek {
    pub fn from_proto(proto: PeekProto) -> Self {
        Self {
            channel_index: proto.channel_index,
        }
    }

    pub fn to_proto(self) -> PeekProto {
        PeekProto {
            channel_index: self.channel_index,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Produce(ProduceEvent),
    Consume(ConsumeEvent),
    Comm(CommEvent),
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProduceEvent {
    pub channels_hash: ByteString,
    pub hash: ByteString,
    pub persistent: bool,
    pub times_repeated: i32,
    pub is_deterministic: bool,
    pub output_value: Vec<ByteString>,
    /// Indicates whether this produce event represents a failed non-deterministic process.
    pub failed: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ConsumeEvent {
    pub channels_hashes: Vec<ByteString>,
    pub hash: ByteString,
    pub persistent: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CommEvent {
    pub consume: ConsumeEvent,
    pub produces: Vec<ProduceEvent>,
    pub peeks: Vec<Peek>,
}

impl Event {
    pub fn from_proto(proto: EventProto) -> Result<Event, String> {
        match proto.event_instance {
            Some(event_proto::EventInstance::Produce(pe)) => {
                Ok(Event::Produce(ProduceEvent::from_proto(pe)))
            }
            Some(event_proto::EventInstance::Consume(ce)) => {
                Ok(Event::Consume(ConsumeEvent::from_proto(ce)))
            }
            Some(event_proto::EventInstance::Comm(CommEventProto {
                consume,
                produces,
                peeks,
            })) => Ok(Event::Comm(CommEvent {
                consume: ConsumeEvent::from_proto(
                    consume.ok_or_else(|| "Missing consume field".to_string())?,
                ),
                produces: produces.into_iter().map(ProduceEvent::from_proto).collect(),
                peeks: peeks.into_iter().map(Peek::from_proto).collect(),
            })),

            _ => Err("Received malformed Event: None".to_string()),
        }
    }

    pub fn to_proto(&self) -> EventProto {
        match self {
            Event::Produce(pe) => EventProto {
                event_instance: Some(event_proto::EventInstance::Produce(pe.clone().to_proto())),
            },
            Event::Consume(ce) => EventProto {
                event_instance: Some(event_proto::EventInstance::Consume(ce.clone().to_proto())),
            },
            Event::Comm(cme) => EventProto {
                event_instance: Some(event_proto::EventInstance::Comm(cme.clone().to_proto())),
            },
        }
    }
}

impl ProduceEvent {
    pub fn to_proto(self) -> ProduceEventProto {
        ProduceEventProto {
            channels_hash: self.channels_hash,
            hash: self.hash,
            persistent: self.persistent,
            times_repeated: self.times_repeated,
            is_deterministic: self.is_deterministic,
            output_value: self.output_value,
            failed: self.failed,
        }
    }

    pub fn from_proto(proto: ProduceEventProto) -> Self {
        ProduceEvent {
            channels_hash: proto.channels_hash,
            hash: proto.hash,
            persistent: proto.persistent,
            times_repeated: proto.times_repeated,
            is_deterministic: proto.is_deterministic,
            output_value: proto.output_value,
            failed: proto.failed,
        }
    }
}

impl ConsumeEvent {
    pub fn to_proto(self) -> ConsumeEventProto {
        ConsumeEventProto {
            channels_hashes: self.channels_hashes,
            hash: self.hash,
            persistent: self.persistent,
        }
    }

    pub fn from_proto(proto: ConsumeEventProto) -> Self {
        ConsumeEvent {
            channels_hashes: proto.channels_hashes,
            hash: proto.hash,
            persistent: proto.persistent,
        }
    }
}

impl CommEvent {
    pub fn to_proto(self) -> CommEventProto {
        CommEventProto {
            consume: Some(self.consume.to_proto()),
            produces: self.produces.into_iter().map(|pe| pe.to_proto()).collect(),
            peeks: self.peeks.into_iter().map(|pk| pk.to_proto()).collect(),
        }
    }

    pub fn from_proto(
        consume: ConsumeEventProto,
        produces: Vec<ProduceEventProto>,
        peeks: Vec<PeekProto>,
    ) -> Self {
        CommEvent {
            consume: ConsumeEvent::from_proto(consume),
            produces: produces.into_iter().map(ProduceEvent::from_proto).collect(),
            peeks: peeks.into_iter().map(Peek::from_proto).collect(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bond {
    pub validator: ByteString,
    pub stake: TokenAmount,
}

impl Bond {
    pub fn from_proto(proto: BondProto) -> Result<Self, String> {
        Ok(Self {
            validator: proto.validator,
            stake: TokenAmount::from_wire(&proto.stake)?,
        })
    }

    pub fn to_proto(self) -> BondProto {
        BondProto {
            validator: self.validator,
            stake: self.stake.to_wire().to_vec().into(),
        }
    }
}

/// One ejection's freeze: over block numbers from the floor the ejection
/// passed at through the block that paid its rejoin, or open while the
/// validator is still ejected; and over the frozen validator's own blocks
/// off its chain below `from_hash`, its last block at that floor (empty when
/// the floor holds none), however low their numbers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FreezeInterval {
    pub from: i64,
    pub from_hash: ByteString,
    pub rejoin: Option<Rejoin>,
}

/// A paid rejoin: the block that paid it and the topup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rejoin {
    pub at: i64,
    pub topup: TokenAmount,
}

impl FreezeInterval {
    /// Whether the freeze covers a block numbered `number`, for the frozen
    /// validator's bucket. `own_on_chain` is set when the frozen validator
    /// sent the block, and says whether the block is on its chain below
    /// `from_hash`. A block it signs after the freeze began is not, whatever
    /// its number: one built on old parents carries a low number, and a
    /// recovery may reuse a sequence number.
    pub fn covers(&self, number: i64, own_on_chain: Option<bool>) -> bool {
        let before_rejoin = self
            .rejoin
            .as_ref()
            .is_none_or(|rejoin| number <= rejoin.at);
        before_rejoin && (self.from <= number || own_on_chain == Some(false))
    }

    fn from_proto(proto: FreezeIntervalProto) -> Result<Self, String> {
        Ok(Self {
            from: proto.from,
            from_hash: proto.from_hash,
            rejoin: proto
                .rejoin
                .map(|rejoin| {
                    Ok::<_, String>(Rejoin {
                        at: rejoin.at,
                        topup: TokenAmount::from_wire(&rejoin.topup)?,
                    })
                })
                .transpose()?,
        })
    }

    fn to_proto(&self) -> FreezeIntervalProto {
        FreezeIntervalProto {
            from: self.from,
            from_hash: self.from_hash.clone(),
            rejoin: self.rejoin.as_ref().map(|rejoin| RejoinProto {
                at: rejoin.at,
                topup: rejoin.topup.to_wire().to_vec().into(),
            }),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ClaimFamily {
    Eject,
    Rejoin,
    Overflow,
}

impl ClaimFamily {
    /// The family's name in the proof-of-stake contract.
    pub fn contract_name(self) -> &'static str {
        match self {
            Self::Eject => "eject",
            Self::Rejoin => "rejoin",
            Self::Overflow => "overflow",
        }
    }

    fn from_proto(family: i32) -> Result<Self, String> {
        match ClaimFamilyProto::try_from(family) {
            Ok(ClaimFamilyProto::ClaimFamilyEject) => Ok(ClaimFamily::Eject),
            Ok(ClaimFamilyProto::ClaimFamilyRejoin) => Ok(ClaimFamily::Rejoin),
            Ok(ClaimFamilyProto::ClaimFamilyOverflow) => Ok(ClaimFamily::Overflow),
            Ok(ClaimFamilyProto::ClaimFamilyUnspecified) | Err(_) => {
                Err(format!("Unknown claim family {family}"))
            }
        }
    }

    fn to_proto(self) -> i32 {
        match self {
            ClaimFamily::Eject => ClaimFamilyProto::ClaimFamilyEject as i32,
            ClaimFamily::Rejoin => ClaimFamilyProto::ClaimFamilyRejoin as i32,
            ClaimFamily::Overflow => ClaimFamilyProto::ClaimFamilyOverflow as i32,
        }
    }
}

/// A claim recorded in PoS state, named by its family, its target, the block
/// number it was opened at and the validator that opened it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ClaimId {
    pub family: ClaimFamily,
    pub target: ByteString,
    pub opened_at: i64,
    pub proposer: ByteString,
}

impl ClaimId {
    pub fn from_proto(proto: ClaimIdProto) -> Result<Self, String> {
        Ok(Self {
            family: ClaimFamily::from_proto(proto.family)?,
            target: proto.target,
            opened_at: proto.opened_at,
            proposer: proto.proposer,
        })
    }

    pub fn to_proto(&self) -> ClaimIdProto {
        ClaimIdProto {
            family: self.family.to_proto(),
            target: self.target.clone(),
            opened_at: self.opened_at,
            proposer: self.proposer.clone(),
        }
    }
}

/// What a nay on an overflow claim was decided under: the claim's amount, and
/// what the voting block's floor records of the claimant — its total paid and
/// its freezes, oldest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverflowTestimony {
    pub amount: TokenAmount,
    pub floor_number: i64,
    pub claimed_total: TokenAmount,
    pub freezes: Vec<FreezeInterval>,
}

impl OverflowTestimony {
    fn from_proto(proto: OverflowTestimonyProto) -> Result<Self, String> {
        Ok(Self {
            amount: TokenAmount::from_wire(&proto.amount)?,
            floor_number: proto.floor_number,
            claimed_total: TokenAmount::from_wire(&proto.claimed_total)?,
            freezes: proto
                .freezes
                .into_iter()
                .map(FreezeInterval::from_proto)
                .collect::<Result<_, _>>()?,
        })
    }

    fn to_proto(&self) -> OverflowTestimonyProto {
        OverflowTestimonyProto {
            amount: self.amount.to_wire().to_vec().into(),
            floor_number: self.floor_number,
            claimed_total: self.claimed_total.to_wire().to_vec().into(),
            freezes: self.freezes.iter().map(FreezeInterval::to_proto).collect(),
        }
    }
}

// Last finalized state

pub struct StoreNodeKey {
    pub hash: Blake2b256Hash,
    pub index: Option<Byte>,
}

impl StoreNodeKey {
    // Encoding of non-existent index for store node (Skip or Leaf node)
    const NONE_INDEX: i32 = 0x100;

    pub fn from_proto(proto: StoreNodeKeyProto) -> Result<(Blake2b256Hash, Option<Byte>), String> {
        if proto.hash.len() as i64 != HASH_LENGTH {
            return Err(format!(
                "StoreNodeKey hash must be {} bytes, got {}",
                HASH_LENGTH,
                proto.hash.len()
            ));
        }

        // Key hash
        let hash_bytes = Blake2b256Hash::from_bytes(proto.hash.to_vec());

        // Relative branch index / max 8-bit
        let idx = if proto.index == Self::NONE_INDEX {
            None
        } else {
            Some(proto.index as u8)
        };

        Ok((hash_bytes, idx))
    }

    pub fn to_proto(s: &(Blake2b256Hash, Option<Byte>)) -> StoreNodeKeyProto {
        StoreNodeKeyProto {
            hash: s.0.bytes().into(),
            index: s.1.map(|b| b as i32).unwrap_or(Self::NONE_INDEX),
        }
    }
}

fn store_value_key(key: &[u8]) -> Result<Blake2b256Hash, String> {
    if key.len() as i64 != HASH_LENGTH {
        return Err(format!(
            "Store value key must be {} bytes, got {}",
            HASH_LENGTH,
            key.len()
        ));
    }
    Ok(Blake2b256Hash::from_bytes(key.to_vec()))
}

fn store_value_size(name: &str, size: i64) -> Result<u64, String> {
    u64::try_from(size).map_err(|_| format!("Store value {name} must not be negative, got {size}"))
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct StoreValuePartRequest {
    pub key: Blake2b256Hash,
    pub offset: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StoreValuePart {
    pub key: Blake2b256Hash,
    pub offset: u64,
    pub content: ByteString,
    pub size: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct StoreItemsMessageRequest {
    pub start_path: Vec<(Blake2b256Hash, Option<Byte>)>,
    pub skip: i32,
    pub take: i32,
    pub max_bytes: u64,
    pub accepts_deferred: bool,
    pub value_part: Option<StoreValuePartRequest>,
}

impl StoreItemsMessageRequest {
    pub fn from_proto(proto: StoreItemsMessageRequestProto) -> Result<Self, String> {
        Ok(Self {
            start_path: proto
                .start_path
                .into_iter()
                .map(StoreNodeKey::from_proto)
                .collect::<Result<_, _>>()?,
            skip: proto.skip,
            take: proto.take,
            max_bytes: u64::try_from(proto.max_bytes).unwrap_or(0),
            accepts_deferred: proto.accepts_deferred,
            value_part: proto
                .value_part
                .map(|part| {
                    Ok::<_, String>(StoreValuePartRequest {
                        key: store_value_key(&part.key)?,
                        offset: store_value_size("offset", part.offset)?,
                    })
                })
                .transpose()?,
        })
    }

    pub fn to_proto(self) -> StoreItemsMessageRequestProto {
        StoreItemsMessageRequestProto {
            start_path: self.start_path.iter().map(StoreNodeKey::to_proto).collect(),
            skip: self.skip,
            take: self.take,
            max_bytes: i64::try_from(self.max_bytes).unwrap_or(i64::MAX),
            accepts_deferred: self.accepts_deferred,
            value_part: self.value_part.map(|part| StoreValuePartRequestProto {
                key: part.key.bytes().into(),
                offset: i64::try_from(part.offset).unwrap_or(i64::MAX),
            }),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct StoreItemsMessage {
    pub start_path: Vec<(Blake2b256Hash, Option<Byte>)>,
    pub last_path: Vec<(Blake2b256Hash, Option<Byte>)>,
    pub history_items: Vec<(Blake2b256Hash, ByteString)>,
    pub data_items: Vec<(Blake2b256Hash, ByteString)>,
    pub page_take: i32,
    pub deferred_data: bool,
    pub value_part: Option<StoreValuePart>,
}

impl StoreItemsMessage {
    pub fn pretty(self) -> String {
        let start: String = self
            .start_path
            .iter()
            .map(RSpaceExporterInstance::path_pretty)
            .collect();

        let last: String = self
            .last_path
            .iter()
            .map(RSpaceExporterInstance::path_pretty)
            .collect();

        let history_size = self.history_items.len();
        let data_size = self.data_items.len();

        format!(
            "StoreItemsMessage(history: {:?}, data: {:?}, deferred: {:?}, value part: {:?}, start: \
             {:?}, last: {:?})",
            history_size,
            data_size,
            self.deferred_data,
            self.value_part
                .map(|part| (part.offset, part.content.len())),
            start,
            last
        )
    }

    pub fn from_proto(proto: StoreItemsMessageProto) -> Result<Self, String> {
        Ok(Self {
            start_path: proto
                .start_path
                .into_iter()
                .map(StoreNodeKey::from_proto)
                .collect::<Result<_, _>>()?,
            last_path: proto
                .last_path
                .into_iter()
                .map(StoreNodeKey::from_proto)
                .collect::<Result<_, _>>()?,
            history_items: proto
                .history_items
                .into_iter()
                .map(|store_item_proto| {
                    (
                        Blake2b256Hash::from_bytes(store_item_proto.key.to_vec()),
                        store_item_proto.value,
                    )
                })
                .collect(),
            data_items: proto
                .data_items
                .into_iter()
                .map(|store_item_proto| {
                    (
                        Blake2b256Hash::from_bytes(store_item_proto.key.to_vec()),
                        store_item_proto.value,
                    )
                })
                .collect(),
            page_take: proto.page_take,
            deferred_data: proto.deferred_data,
            value_part: proto
                .value_part
                .map(|part| {
                    Ok::<_, String>(StoreValuePart {
                        key: store_value_key(&part.key)?,
                        offset: store_value_size("offset", part.offset)?,
                        content: part.content,
                        size: store_value_size("size", part.size)?,
                    })
                })
                .transpose()?,
        })
    }

    pub fn to_proto(self) -> StoreItemsMessageProto {
        StoreItemsMessageProto {
            start_path: self.start_path.iter().map(StoreNodeKey::to_proto).collect(),
            last_path: self.last_path.iter().map(StoreNodeKey::to_proto).collect(),
            history_items: self
                .history_items
                .into_iter()
                .map(|(key, value)| StoreItemProto {
                    key: key.bytes().into(),
                    value,
                })
                .collect(),
            data_items: self
                .data_items
                .into_iter()
                .map(|(key, value)| StoreItemProto {
                    key: key.bytes().into(),
                    value,
                })
                .collect(),
            page_take: self.page_take,
            deferred_data: self.deferred_data,
            value_part: self.value_part.map(|part| StoreValuePartProto {
                key: part.key.bytes().into(),
                offset: i64::try_from(part.offset).unwrap_or(i64::MAX),
                content: part.content,
                size: i64::try_from(part.size).unwrap_or(i64::MAX),
            }),
        }
    }
}

/// Peer's "this subtree has been retention-swept past my horizon" answer to a
/// [`StoreItemsMessageRequest`]. Issue #1157: mirrors
/// [`BlockPrunedResponse`] for block bodies onto the rspace-history wire so
/// a joiner gets an explicit "pruned below height N" answer instead of a
/// silent dropped request. See `StoreItemsPrunedResponseProto` for the field
/// semantics.
#[derive(Clone, Debug, PartialEq)]
pub struct StoreItemsPrunedResponse {
    pub start_path: Vec<(Blake2b256Hash, Option<Byte>)>,
    pub retention_floor: i64,
}

impl StoreItemsPrunedResponse {
    pub fn from_proto(proto: StoreItemsPrunedResponseProto) -> Result<Self, String> {
        Ok(Self {
            start_path: proto
                .start_path
                .into_iter()
                .map(StoreNodeKey::from_proto)
                .collect::<Result<_, _>>()?,
            retention_floor: proto.retention_floor,
        })
    }

    pub fn to_proto(self) -> StoreItemsPrunedResponseProto {
        StoreItemsPrunedResponseProto {
            start_path: self.start_path.iter().map(StoreNodeKey::to_proto).collect(),
            retention_floor: self.retention_floor,
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::strategy::{Strategy, ValueTree};
    use proptest::test_runner::TestRunner;

    use super::*;
    use crate::rust::block_implicits::{get_random_block_default, signed_deploy_data_gen};

    type Bytes = prost::bytes::Bytes;

    fn signed_deploy() -> Signed<DeployData> {
        signed_deploy_data_gen()
            .new_tree(&mut TestRunner::default())
            .unwrap()
            .current()
    }

    fn produce_event() -> ProduceEvent {
        ProduceEvent {
            channels_hash: Bytes::from_static(b"chan"),
            hash: Bytes::from_static(b"produce"),
            persistent: true,
            times_repeated: 2,
            is_deterministic: false,
            output_value: vec![Bytes::from_static(b"out")],
            failed: true,
        }
    }

    fn consume_event() -> ConsumeEvent {
        ConsumeEvent {
            channels_hashes: vec![Bytes::from_static(b"c1"), Bytes::from_static(b"c2")],
            hash: Bytes::from_static(b"consume"),
            persistent: false,
        }
    }

    fn hash32(fill: u8) -> Blake2b256Hash { Blake2b256Hash::from_bytes(vec![fill; 32]) }

    #[test]
    fn bond_wire_encoding_covers_the_token_range() {
        for stake in [
            BigInt::from(0),
            i64::MAX.into(),
            BigInt::from(1) << 63usize,
            BigInt::from(1) << 128usize,
            TokenAmount::max().into_bigint(),
        ] {
            let bond = Bond {
                validator: Bytes::from_static(b"validator"),
                stake: TokenAmount::new(stake).unwrap(),
            };
            let wire = bond.clone().to_proto();
            assert_eq!(wire.stake.len(), 32);
            let decoded = BondProto::decode(wire.encode_to_vec().as_slice()).unwrap();
            assert_eq!(Bond::from_proto(decoded).unwrap(), bond);
        }
    }

    #[test]
    fn bond_wire_encoding_rejects_missing_or_wrong_width_amounts() {
        for len in [0, 1, 31, 33] {
            assert!(Bond::from_proto(BondProto {
                validator: Bytes::new(),
                stake: vec![0; len].into(),
            })
            .is_err());
        }
    }

    #[test]
    fn rejected_deploy_decodes_legacy_wire_format() {
        let legacy = [0x0a, 0x03, b's', b'i', b'g'];
        let decoded = RejectedDeployProto::decode(legacy.as_slice()).unwrap();
        let record = RejectedDeploy::from_proto(decoded);

        assert_eq!(record.sig, ByteString::from_static(b"sig"));
        assert!(!record.duplicate);
        assert!(record.carrier.is_empty());
    }

    #[test]
    fn hash_addressed_messages_round_trip() {
        let has_block = HasBlock {
            hash: Bytes::from_static(b"h1"),
        };
        assert_eq!(
            HasBlock::from_proto(has_block.clone().to_proto()),
            has_block
        );

        let has_block_request = HasBlockRequest {
            hash: Bytes::from_static(b"h2"),
        };
        assert_eq!(
            HasBlockRequest::from_proto(has_block_request.clone().to_proto()),
            has_block_request
        );

        let block_request = BlockRequest {
            hash: Bytes::from_static(b"h3"),
        };
        assert_eq!(
            BlockRequest::from_proto(block_request.clone().to_proto()),
            block_request
        );
    }

    #[test]
    fn block_pruned_response_round_trip() {
        let resp = BlockPrunedResponse {
            hash: Bytes::from_static(b"pruned-hash"),
            block_height: 12_345,
            prune_floor: 12_000,
        };
        assert_eq!(
            BlockPrunedResponse::from_proto(resp.clone().to_proto()),
            resp
        );
    }

    #[test]
    fn block_pruned_response_from_casper_message_dispatch() {
        let proto = BlockPrunedResponseProto {
            hash: Bytes::from_static(b"abc"),
            block_height: 7,
            prune_floor: 3,
        };
        match CasperMessage::from_block_pruned_response(proto.clone()) {
            CasperMessage::BlockPrunedResponse(resp) => {
                assert_eq!(resp.hash, proto.hash);
                assert_eq!(resp.block_height, proto.block_height);
                assert_eq!(resp.prune_floor, proto.prune_floor);
            }
            other => panic!("expected BlockPrunedResponse variant, got {:?}", other),
        }
    }

    #[test]
    fn identifier_messages_round_trip() {
        let block_hash_message = BlockHashMessage {
            block_hash: Bytes::from_static(b"hash"),
            block_creator: Bytes::from_static(b"creator"),
        };
        assert_eq!(
            BlockHashMessage::from_proto(block_hash_message.clone().to_proto()),
            block_hash_message
        );

        let no_approved = NoApprovedBlockAvailable {
            identifier: "id".to_string(),
            node_identifier: "node".to_string(),
        };
        assert_eq!(
            NoApprovedBlockAvailable::from_proto(no_approved.clone().to_proto()),
            no_approved
        );

        let approved_request = ApprovedBlockRequest {
            identifier: "id".to_string(),
            trim_state: true,
        };
        assert_eq!(
            ApprovedBlockRequest::from_proto(approved_request.clone().to_proto()),
            approved_request
        );

        let tip_request = ForkChoiceTipRequest {
            recovery_intent: Some(RecoveryIntent {
                validator: Bytes::from_static(&[1; 65]),
                recovery_id: Bytes::from_static(&[2; 32]),
                anchor_hash: Bytes::from_static(&[3; 32]),
                sig: Bytes::from_static(&[4; 64]),
            }),
        };
        assert_eq!(
            ForkChoiceTipRequest::from_proto(tip_request.clone().to_proto()),
            tip_request
        );
    }

    #[test]
    fn block_message_round_trips_through_proto() {
        let block = get_random_block_default();
        let round_tripped = BlockMessage::from_proto(block.to_proto()).unwrap();
        assert_eq!(round_tripped, block);
    }

    #[test]
    fn block_message_from_proto_requires_header_and_body() {
        let block = get_random_block_default();

        let mut missing_header = block.to_proto();
        missing_header.header = None;
        assert_eq!(
            BlockMessage::from_proto(missing_header),
            Err("Missing header field".to_string())
        );

        let mut missing_body = block.to_proto();
        missing_body.body = None;
        assert_eq!(
            BlockMessage::from_proto(missing_body),
            Err("Missing body field".to_string())
        );
    }

    #[test]
    fn block_message_to_string_pretty_prints() {
        let block = get_random_block_default();
        let rendered = block.clone().to_string();
        assert!(rendered.contains(&format!("#{}", block.body.state.block_number)));
    }

    #[test]
    fn unapproved_block_and_block_approval_round_trip() {
        let block = get_random_block_default();
        let candidate = ApprovedBlockCandidate {
            block,
            required_sigs: 3,
        };

        let unapproved = UnapprovedBlock {
            candidate: candidate.clone(),
            timestamp: 11,
            duration: 22,
        };
        assert_eq!(
            UnapprovedBlock::from_proto(unapproved.clone().to_proto()).unwrap(),
            unapproved
        );

        let approval = BlockApproval {
            candidate: candidate.clone(),
            sig: Signature {
                public_key: Bytes::from_static(b"pk"),
                algorithm: "secp256k1".to_string(),
                sig: Bytes::from_static(b"sig"),
            },
        };
        assert_eq!(
            BlockApproval::from_proto(approval.clone().to_proto()).unwrap(),
            approval
        );

        assert_eq!(
            BlockApproval::from_proto(BlockApprovalProto {
                candidate: None,
                sig: None,
            }),
            Err("Missing candidate field".to_string())
        );
        assert_eq!(
            UnapprovedBlock::from_proto(UnapprovedBlockProto {
                candidate: None,
                timestamp: 0,
                duration: 0,
            }),
            Err("Missing candidate field".to_string())
        );
    }

    #[test]
    fn events_round_trip_through_proto() {
        let produce = Event::Produce(produce_event());
        assert_eq!(Event::from_proto(produce.to_proto()).unwrap(), produce);

        let consume = Event::Consume(consume_event());
        assert_eq!(Event::from_proto(consume.to_proto()).unwrap(), consume);

        let comm = Event::Comm(CommEvent {
            consume: consume_event(),
            produces: vec![produce_event()],
            peeks: vec![Peek { channel_index: 4 }],
        });
        assert_eq!(Event::from_proto(comm.to_proto()).unwrap(), comm);
    }

    #[test]
    fn empty_event_proto_is_rejected() {
        assert_eq!(
            Event::from_proto(EventProto {
                event_instance: None,
            }),
            Err("Received malformed Event: None".to_string())
        );
    }

    #[test]
    fn processed_deploy_round_trips_and_derives_values() {
        let deploy = signed_deploy();
        let processed = ProcessedDeploy {
            deploy: deploy.clone(),
            cost: PCost { cost: 100 },
            deploy_log: vec![Event::Produce(produce_event())],
            user_log: 0..1,
            is_failed: true,
            system_deploy_error: Some("boom".to_string()),
        };
        assert_eq!(
            ProcessedDeploy::from_proto(processed.clone().to_proto()).unwrap(),
            processed
        );

        let empty = ProcessedDeploy::empty(deploy.clone());
        assert_eq!(empty.cost, PCost { cost: 0 });
        assert!(!empty.is_failed);
        assert_eq!(empty.system_deploy_error, None);
        assert_eq!(
            ProcessedDeploy::from_proto(empty.clone().to_proto()).unwrap(),
            empty
        );

        let expected_refund =
            (deploy.data.phlo_limit - 100).max(0) * deploy.data.phlo_price.as_bigint();
        assert_eq!(processed.refund_amount(), expected_refund);

        let info = processed.clone().to_deploy_info();
        assert_eq!(info.term, deploy.data.term);
        assert_eq!(info.cost, 100);
        assert!(info.errored);
        assert_eq!(info.system_deploy_error, "boom".to_string());
        assert_eq!(info.sig, hex::encode(&deploy.sig));
    }

    #[test]
    fn a_user_log_outside_the_deploy_log_is_rejected() {
        let logged = |user_log_start, user_log_end| ProcessedDeployProto {
            user_log_start,
            user_log_end,
            ..ProcessedDeploy {
                deploy: signed_deploy(),
                cost: PCost { cost: 1 },
                deploy_log: vec![Event::Produce(produce_event())],
                user_log: 0..1,
                is_failed: false,
                system_deploy_error: None,
            }
            .to_proto()
        };
        assert!(ProcessedDeploy::from_proto(logged(0, 2)).is_err());
        assert!(ProcessedDeploy::from_proto(logged(1, 0)).is_err());
        assert_eq!(
            ProcessedDeploy::from_proto(logged(1, 1)).unwrap().user_log,
            1..1
        );
    }

    fn link(seed: u8) -> EvidenceLink {
        EvidenceLink {
            justification_count: u32::from(seed),
            justifications_tree: [seed; 32],
            previous: JustificationEntry {
                justification: Justification {
                    validator: Bytes::from(vec![0x04; 65]),
                    latest_block_hash: Bytes::from(vec![seed; 32]),
                },
                proof: crypto::rust::hash::merkle::MerkleProof {
                    index: u32::from(seed),
                    siblings: vec![([seed + 1; 32], true)],
                },
            },
            statements: vec![Statement::Recovery {
                recovery_id: Bytes::from(vec![seed; 32]),
                recovered_to: Bytes::from(vec![seed + 2; 32]),
                unheard: Vec::new(),
            }],
            withheld_roots: vec![[seed + 3; 32]],
        }
    }

    fn commitment(seed: u8) -> BlockCommitment {
        BlockCommitment {
            header: Header {
                parents_hash_list: vec![Bytes::from(vec![seed; 32])],
                timestamp: i64::from(seed),
                version: 1,
                extra_bytes: Bytes::new(),
                chain_id: Bytes::from(vec![seed; 32]),
            },
            pre_state_hash: Bytes::from(vec![seed; 32]),
            post_state_hash: Bytes::from(vec![seed + 1; 32]),
            bonds_root: [seed + 2; 32],
            justifications_root: [seed + 7; 32],
            block_number: i64::from(seed),
            rejected_root: [seed + 3; 32],
            applied_from_scope_root: [seed + 4; 32],
            statements_root: [seed + 5; 32],
            floor: Some(FinalizedFloor {
                floor_hash: Bytes::from(vec![seed + 8; 32]),
                floor_number: i64::from(seed),
                frontier_hash: Bytes::from(vec![seed + 9; 32]),
                frontier_number: i64::from(seed),
            }),
            merge_base: Bytes::new(),
            body_extra_bytes: Bytes::new(),
            sender: Bytes::from(vec![0x04; 65]),
            sig_algorithm: "secp256k1".to_string(),
            seq_num: 3,
            shard_id: "root".to_string(),
            extra_bytes: Bytes::new(),
            deploys_root: [seed + 5; 32],
            sig: Bytes::from(vec![seed + 6; 70]),
        }
    }

    #[test]
    fn a_commitment_root_must_be_32_bytes() {
        let mut proto = commitment(1).to_proto();
        assert_eq!(
            BlockCommitment::from_proto(proto.clone()),
            Ok(commitment(1))
        );
        proto.justifications_root = Bytes::from(vec![8; 31]);
        assert!(BlockCommitment::from_proto(proto).is_err());
    }

    #[test]
    fn system_deploy_data_round_trips_all_variants() {
        let linked = |seed: u8| LinkedBlock {
            block: commitment(seed),
            link: link(seed),
        };
        let lie = |contradiction| {
            SlashEvidence::LyingCommitment(Box::new(LyingCommitmentEvidence {
                block: linked(1),
                previous: Some(linked(2)),
                contradiction,
                above: vec![linked(3), linked(4)],
                named: vec![linked(5)],
            }))
        };
        for evidence in [
            SlashEvidence::Equivocation(EquivocationEvidence {
                first: commitment(1),
                second: commitment(9),
                first_link: link(1),
                second_link: link(9),
            }),
            lie(Contradiction::Cited(link(6).previous)),
            lie(Contradiction::Finalized(vec![commitment(7), commitment(8)])),
            SlashEvidence::DishonestVote(Box::new(DishonestVoteEvidence {
                vote_block: commitment(10),
                claim: ClaimId {
                    family: ClaimFamily::Overflow,
                    target: Bytes::from(vec![0x06; 65]),
                    opened_at: 4,
                    proposer: Bytes::from(vec![0x07; 65]),
                },
            })),
        ] {
            let slash = SystemDeployData::create_slash(evidence, PublicKey::from_bytes(b"issuer"));
            assert_eq!(
                SystemDeployData::from_proto(SystemDeployData::to_proto(slash.clone())).unwrap(),
                slash
            );
        }
        let mut both = SystemDeployData::to_proto(SystemDeployData::create_slash(
            lie(Contradiction::Finalized(Vec::new())),
            PublicKey::from_bytes(b"issuer"),
        ));
        let mut lie_and_vote = both.clone();
        if let Some(SystemDeploy::SlashSystemDeploy(slash)) = both.system_deploy.as_mut() {
            slash.first = Some(commitment(1).to_proto());
        }
        assert!(SystemDeployData::from_proto(both).is_err());
        if let Some(SystemDeploy::SlashSystemDeploy(slash)) = lie_and_vote.system_deploy.as_mut() {
            slash.dishonest_vote = Some(DishonestVoteEvidenceProto {
                vote_block: Some(commitment(10).to_proto()),
                claim: Some(
                    ClaimId {
                        family: ClaimFamily::Overflow,
                        target: Bytes::from(vec![0x06; 65]),
                        opened_at: 4,
                        proposer: Bytes::from(vec![0x07; 65]),
                    }
                    .to_proto(),
                ),
            });
        }
        assert!(
            SystemDeployData::from_proto(lie_and_vote).is_err(),
            "a slash carries one kind of evidence"
        );

        let recorded = HandoffRecord {
            epoch: 3,
            committee: vec![Bond {
                validator: Bytes::from(vec![0x04; 65]),
                stake: 10.into(),
            }],
            commitments: vec![commitment(2)],
            unheard: vec![Unheard {
                validator: Bytes::from(vec![0x05; 65]),
                proofs: vec![UnheardProof {
                    justification_count: 3,
                    justifications_tree: [9; 32],
                    below: Some(JustificationEntry {
                        justification: Justification {
                            validator: Bytes::from(vec![0x04; 65]),
                            latest_block_hash: Bytes::from(vec![1; 32]),
                        },
                        proof: crypto::rust::hash::merkle::MerkleProof {
                            index: 1,
                            siblings: vec![([2; 32], false), ([3; 32], true)],
                        },
                    }),
                    above: None,
                }],
            }],
            handoff_proofs: vec![StatementProof {
                within: crypto::rust::hash::merkle::MerkleProof {
                    index: 2,
                    siblings: vec![([6; 32], true)],
                },
                kind_roots: vec![[7; 32], [8; 32], [9; 32]],
            }],
        };
        for close in [
            SystemDeployData::create_close(None),
            SystemDeployData::create_close(Some(recorded)),
        ] {
            assert_eq!(
                SystemDeployData::from_proto(SystemDeployData::to_proto(close.clone())).unwrap(),
                close
            );
        }

        let claim = |family| ClaimId {
            family,
            target: Bytes::from(vec![0x06; 65]),
            opened_at: 4,
            proposer: Bytes::from(vec![0x07; 65]),
        };
        let resolve = |resolutions| SystemDeployData::ResolveClaims {
            resolutions,
            grace_expiries: vec![Bytes::from(vec![0x08; 65])],
            expiries: vec![claim(ClaimFamily::Overflow)],
            floor_hash: Bytes::from(vec![0x09; 32]),
            floor_number: 12,
        };
        let recorded = SystemDeployData::RecordVotes {
            votes: vec![
                (claim(ClaimFamily::Eject), false),
                (claim(ClaimFamily::Overflow), true),
            ],
        };
        assert_eq!(
            SystemDeployData::from_proto(SystemDeployData::to_proto(recorded.clone())).unwrap(),
            recorded
        );
        let resolved = resolve(vec![
            ClaimResolution {
                claim: claim(ClaimFamily::Eject),
                outcome: ClaimOutcome::Pass,
                from_hash: Some(ByteString::new()),
            },
            ClaimResolution {
                claim: claim(ClaimFamily::Rejoin),
                outcome: ClaimOutcome::Fail,
                from_hash: None,
            },
        ]);
        assert_eq!(
            SystemDeployData::from_proto(SystemDeployData::to_proto(resolved.clone())).unwrap(),
            resolved
        );
        for unfrozen in [
            ClaimResolution {
                claim: claim(ClaimFamily::Eject),
                outcome: ClaimOutcome::Pass,
                from_hash: None,
            },
            ClaimResolution {
                claim: claim(ClaimFamily::Eject),
                outcome: ClaimOutcome::Fail,
                from_hash: Some(ByteString::from(vec![3u8; 32])),
            },
        ] {
            assert!(
                SystemDeployData::from_proto(SystemDeployData::to_proto(resolve(vec![
                    unfrozen.clone()
                ])))
                .is_err(),
                "{unfrozen:?}"
            );
        }

        assert_eq!(
            SystemDeployData::from_proto(SystemDeployData::to_proto(SystemDeployData::Empty)),
            Err("Missing system deploy field".to_string())
        );
    }

    #[test]
    fn processed_system_deploy_round_trips_and_folds() {
        let succeeded = ProcessedSystemDeploy::Succeeded {
            event_list: vec![Event::Consume(consume_event())],
            system_deploy: SystemDeployData::create_close(None),
        };
        assert_eq!(
            ProcessedSystemDeploy::from_proto(succeeded.clone().to_proto()).unwrap(),
            succeeded
        );
        assert!(!succeeded.clone().failed());
        assert_eq!(succeeded.fold(|events| events.len(), |_, _| 999), 1);

        let failed = ProcessedSystemDeploy::Failed {
            event_list: vec![],
            error_msg: "went wrong".to_string(),
        };
        assert_eq!(
            ProcessedSystemDeploy::from_proto(failed.clone().to_proto()).unwrap(),
            failed
        );
        assert!(failed.clone().failed());
        assert_eq!(
            failed.fold(|_| "ok".to_string(), |_, msg| msg),
            "went wrong".to_string()
        );
    }

    #[test]
    fn fee_amounts_round_trip_at_uint256_boundaries() {
        for price in [
            BigInt::from(0),
            1.into(),
            i64::MAX.into(),
            BigInt::from(1) << 63,
            BigInt::from(1) << 128,
            TokenAmount::max().into_bigint(),
        ] {
            let mut data = signed_deploy().data;
            data.phlo_limit = 1;
            data.phlo_price = TokenAmount::new(price.clone()).unwrap();
            data.validate_amounts().unwrap();
            assert_eq!(data.total_phlo_charge(), price);
            let bytes = DeployData::encode(data.clone());
            let wire = DeployDataProto::decode(bytes.as_slice()).unwrap();
            assert_eq!(wire.phlo_price.len(), 32);
            assert_eq!(
                TokenAmount::from_wire(&wire.phlo_price).unwrap(),
                data.phlo_price
            );
            assert_eq!(DeployData::decode(bytes).unwrap(), data);
            let json = serde_json::to_value(&data).unwrap();
            assert_eq!(json["phloPrice"], price.to_string());
            assert_eq!(serde_json::from_value::<DeployData>(json).unwrap(), data);
        }
    }

    #[test]
    fn fee_limits_reject_invalid_prices_and_charges() {
        let mut data = signed_deploy().data;
        data.phlo_limit = 2;
        data.phlo_price = TokenAmount::max();
        assert_eq!(
            data.total_phlo_charge(),
            TokenAmount::max().into_bigint() * 2
        );
        assert!(data.validate_amounts().is_err());
        assert!(DeployData::decode(DeployData::encode(data.clone())).is_err());
        data.phlo_price = 1.into();
        data.phlo_limit = -1;
        assert!(data.validate_amounts().is_err());
        data.phlo_limit = 1;
        let mut wire = DeployData::_to_proto(data.clone());
        for length in [0, 1, 31, 33] {
            wire.phlo_price = vec![0; length].into();
            assert!(DeployData::_from_proto(wire.clone()).is_err());
        }
        let mut json = serde_json::to_value(&data).unwrap();
        for price in [
            serde_json::json!(1),
            serde_json::json!("-1"),
            serde_json::json!("01"),
            serde_json::json!((TokenAmount::max().into_bigint() + 1u8).to_string()),
        ] {
            json["phloPrice"] = price;
            assert!(serde_json::from_value::<DeployData>(json.clone()).is_err());
        }
    }

    #[test]
    fn fee_refunds_use_exact_cost_arithmetic_and_prices_are_signed() {
        use crypto::rust::private_key::PrivateKey;
        use crypto::rust::signatures::secp256k1::Secp256k1;
        let mut data = signed_deploy().data;
        data.phlo_limit = 3;
        data.phlo_price = TokenAmount::new(BigInt::from(1) << 128).unwrap();
        let signed = Signed::create(
            data.clone(),
            Box::new(Secp256k1),
            PrivateKey::from_bytes(&[1; 32]),
        )
        .unwrap();
        assert_eq!(
            DeployData::from_proto(DeployData::to_proto_ref(&signed)).unwrap(),
            signed
        );
        let mut tampered = DeployData::to_proto_ref(&signed);
        tampered.phlo_price = TokenAmount::new(data.phlo_price.as_bigint() + 1)
            .unwrap()
            .to_wire()
            .to_vec()
            .into();
        assert!(DeployData::from_proto(tampered).is_err());
        let mut processed = ProcessedDeploy::empty(signed);
        processed.cost.cost = 1;
        assert_eq!(processed.refund_amount(), data.phlo_price.as_bigint() * 2);
        processed.cost.cost = u64::MAX;
        assert_eq!(processed.refund_amount(), BigInt::from(0));
    }

    #[test]
    fn deploy_data_encode_decode_round_trips_expiration() {
        let with_expiration = DeployData {
            term: "Nil".to_string(),
            time_stamp: 1,
            phlo_price: (2).into(),
            phlo_limit: 3,
            valid_after_block_number: 4,
            shard_id: "root".to_string(),
            expiration_timestamp: Some(500),
            parameters: Vec::new(),
        };
        assert_eq!(
            DeployData::decode(DeployData::encode(with_expiration.clone())).unwrap(),
            with_expiration
        );

        let without_expiration = DeployData {
            expiration_timestamp: None,
            ..with_expiration.clone()
        };
        assert_eq!(
            DeployData::decode(DeployData::encode(without_expiration.clone())).unwrap(),
            without_expiration
        );

        assert!(DeployData::decode(vec![0xff, 0xff, 0xff]).is_err());
    }

    #[test]
    fn deploy_data_expiration_and_charge_helpers() {
        let mut deploy = DeployData {
            term: "Nil".to_string(),
            time_stamp: 1,
            phlo_price: (7).into(),
            phlo_limit: 11,
            valid_after_block_number: 0,
            shard_id: "root".to_string(),
            expiration_timestamp: None,
            parameters: Vec::new(),
        };
        assert_eq!(deploy.total_phlo_charge(), BigInt::from(77));
        assert!(!deploy.has_expiration());
        assert!(!deploy.is_expired_at(i64::MAX));

        deploy.expiration_timestamp = Some(100);
        assert!(deploy.has_expiration());
        assert!(!deploy.is_expired_at(100));
        assert!(deploy.is_expired_at(101));
    }

    #[test]
    fn signed_deploy_data_survives_proto_round_trip() {
        let signed = signed_deploy();
        let round_tripped = DeployData::from_proto(DeployData::to_proto_ref(&signed)).unwrap();
        assert_eq!(round_tripped.data, signed.data);
        assert_eq!(round_tripped.sig, signed.sig);
        assert_eq!(round_tripped.pk, signed.pk);
    }

    #[test]
    fn deploy_data_from_proto_rejects_unknown_algorithm_and_bad_signature() {
        let signed = signed_deploy();

        let mut unknown_alg = DeployData::to_proto_ref(&signed);
        unknown_alg.sig_algorithm = "no-such-alg".to_string();
        assert!(DeployData::from_proto(unknown_alg)
            .unwrap_err()
            .contains("Unknown signature algorithm"));

        let mut tampered = DeployData::to_proto_ref(&signed);
        tampered.term = format!("{} ", tampered.term);
        assert!(DeployData::from_proto(tampered).is_err());
    }

    #[test]
    fn store_node_key_round_trips_with_and_without_index() {
        let with_index = (hash32(1), Some(7u8));
        assert_eq!(
            StoreNodeKey::from_proto(StoreNodeKey::to_proto(&with_index)).unwrap(),
            with_index
        );

        let without_index = (hash32(2), None);
        assert_eq!(
            StoreNodeKey::from_proto(StoreNodeKey::to_proto(&without_index)).unwrap(),
            without_index
        );
    }

    #[test]
    fn store_items_messages_round_trip() {
        let request = StoreItemsMessageRequest {
            start_path: vec![(hash32(1), Some(0)), (hash32(2), None)],
            skip: 5,
            take: 10,
            max_bytes: 4 << 20,
            accepts_deferred: true,
            value_part: Some(StoreValuePartRequest {
                key: hash32(5),
                offset: 6,
            }),
        };
        assert_eq!(
            StoreItemsMessageRequest::from_proto(request.clone().to_proto()).unwrap(),
            request
        );

        let message = StoreItemsMessage {
            start_path: vec![(hash32(1), None)],
            last_path: vec![(hash32(2), Some(3))],
            history_items: vec![(hash32(3), Bytes::from_static(b"history"))],
            data_items: vec![(hash32(4), Bytes::from_static(b"data"))],
            page_take: 7,
            deferred_data: true,
            value_part: Some(StoreValuePart {
                key: hash32(6),
                offset: 9,
                content: Bytes::from_static(b"part"),
                size: 13,
            }),
        };
        assert_eq!(
            StoreItemsMessage::from_proto(message.clone().to_proto()).unwrap(),
            message
        );

        let pretty = message.pretty();
        assert!(pretty.starts_with("StoreItemsMessage(history: 1, data: 1"));
    }

    /// Issue #1157: the peer-wire `StoreItemsPrunedResponse` must preserve
    /// `start_path` and `retention_floor` across the proto boundary. A
    /// joiner routes responses back to the originating need by comparing
    /// `start_path` to the request's start_path, and it reads
    /// `retention_floor` to decide whether to select another peer or
    /// deepen its own window. Dropping either value on the wire would
    /// reintroduce the pre-#1157 silent-timeout behaviour.
    #[test]
    fn store_items_pruned_response_round_trip() {
        let response = StoreItemsPrunedResponse {
            start_path: vec![(hash32(1), Some(0)), (hash32(2), None)],
            retention_floor: 42,
        };
        assert_eq!(
            StoreItemsPrunedResponse::from_proto(response.clone().to_proto()).unwrap(),
            response
        );
    }

    #[test]
    fn store_node_key_rejects_a_hash_that_is_not_32_bytes() {
        for len in [0usize, 3, 31, 33] {
            let key = StoreNodeKeyProto {
                hash: Bytes::from(vec![7u8; len]),
                index: 0x100,
            };
            assert!(StoreNodeKey::from_proto(key.clone()).is_err(), "len {len}");

            let request = StoreItemsMessageRequestProto {
                start_path: vec![StoreNodeKey::to_proto(&(hash32(1), None)), key.clone()],
                skip: 0,
                take: 1,
                ..Default::default()
            };
            assert!(CasperMessage::from_store_items_message_request(request).is_err());

            let message = StoreItemsMessageProto {
                start_path: vec![],
                last_path: vec![key],
                ..Default::default()
            };
            assert!(CasperMessage::from_store_items_message(message).is_err());
        }
    }

    #[test]
    fn a_malformed_value_key_offset_or_size_is_an_error_not_a_panic() {
        for (key, number) in [(vec![7u8; 31], 0i64), (vec![7u8; 32], -1)] {
            let request = StoreItemsMessageRequestProto {
                value_part: Some(StoreValuePartRequestProto {
                    key: key.clone().into(),
                    offset: number,
                }),
                ..Default::default()
            };
            assert!(StoreItemsMessageRequest::from_proto(request).is_err());

            for (offset, size) in [(number, 1), (0, number)] {
                let part = StoreItemsMessageProto {
                    value_part: Some(StoreValuePartProto {
                        key: key.clone().into(),
                        offset,
                        content: Bytes::new(),
                        size,
                    }),
                    ..Default::default()
                };
                assert!(StoreItemsMessage::from_proto(part).is_err());
            }
        }
    }

    #[test]
    fn casper_message_wrappers_tag_the_right_variant() {
        let hash = Bytes::from_static(b"h");
        assert_eq!(
            CasperMessage::from_has_block(HasBlockProto { hash: hash.clone() }),
            CasperMessage::HasBlock(HasBlock { hash: hash.clone() })
        );
        assert_eq!(
            CasperMessage::from_has_block_request(HasBlockRequestProto { hash: hash.clone() }),
            CasperMessage::HasBlockRequest(HasBlockRequest { hash: hash.clone() })
        );
        assert_eq!(
            CasperMessage::from_block_request(BlockRequestProto { hash: hash.clone() }),
            CasperMessage::BlockRequest(BlockRequest { hash: hash.clone() })
        );
        assert_eq!(
            CasperMessage::from_fork_choice_tip_request(ForkChoiceTipRequestProto::default()),
            CasperMessage::ForkChoiceTipRequest(ForkChoiceTipRequest::default())
        );

        let block = get_random_block_default();
        assert_eq!(
            CasperMessage::from_block_message(block.to_proto()).unwrap(),
            CasperMessage::BlockMessage(block)
        );
    }

    // --- Snapshot chunk-fetch roundtrips (Wave 3, Phase 7b-1) ---

    #[test]
    fn merkle_proof_step_proto_roundtrip() {
        for is_right in [false, true] {
            let step = MerkleProofStep {
                sibling_hash: prost::bytes::Bytes::from(vec![0xAB; 32]),
                is_sibling_right: is_right,
            };
            let roundtripped = MerkleProofStep::from_proto(step.clone().to_proto());
            assert_eq!(roundtripped, step);
        }
    }

    #[test]
    fn get_snapshot_chunk_request_proto_roundtrip() {
        let req = GetSnapshotChunkRequest {
            block_hash: prost::bytes::Bytes::from(vec![0x11; 32]),
            chunk_index: 42,
        };
        let roundtripped = GetSnapshotChunkRequest::from_proto(req.clone().to_proto());
        assert_eq!(roundtripped, req);
    }

    #[test]
    fn snapshot_chunk_response_proto_roundtrip() {
        let resp = SnapshotChunkResponse {
            block_hash: prost::bytes::Bytes::from(vec![0x11; 32]),
            chunk_index: 7,
            chunk_bytes: prost::bytes::Bytes::from(vec![0x22; 1024]),
            chunk_hash: prost::bytes::Bytes::from(vec![0x33; 32]),
            merkle_root: prost::bytes::Bytes::from(vec![0x44; 32]),
            chunk_count: 16,
            merkle_proof: vec![
                MerkleProofStep {
                    sibling_hash: prost::bytes::Bytes::from(vec![0x55; 32]),
                    is_sibling_right: true,
                },
                MerkleProofStep {
                    sibling_hash: prost::bytes::Bytes::from(vec![0x66; 32]),
                    is_sibling_right: false,
                },
            ],
        };
        let roundtripped = SnapshotChunkResponse::from_proto(resp.clone().to_proto());
        assert_eq!(roundtripped, resp);
    }

    #[test]
    fn casper_message_from_get_snapshot_chunk_request() {
        let proto = GetSnapshotChunkRequestProto {
            block_hash: prost::bytes::Bytes::from(vec![0x11; 32]),
            chunk_index: 3,
        };
        let msg = CasperMessage::from_get_snapshot_chunk_request(proto.clone());
        match msg {
            CasperMessage::GetSnapshotChunkRequest(inner) => {
                assert_eq!(inner.block_hash, proto.block_hash);
                assert_eq!(inner.chunk_index, proto.chunk_index);
            }
            _ => panic!("expected GetSnapshotChunkRequest variant"),
        }
    }

    #[test]
    fn casper_message_from_snapshot_chunk_response() {
        let proto = SnapshotChunkResponseProto {
            block_hash: prost::bytes::Bytes::from(vec![0x11; 32]),
            chunk_index: 0,
            chunk_bytes: prost::bytes::Bytes::new(),
            chunk_hash: prost::bytes::Bytes::new(),
            merkle_root: prost::bytes::Bytes::new(),
            chunk_count: 1,
            merkle_proof: Vec::new(),
        };
        let msg = CasperMessage::from_snapshot_chunk_response(proto.clone());
        assert!(matches!(msg, CasperMessage::SnapshotChunkResponse(_)));
    }

    // --- HasSnapshot lookup pair roundtrips (Wave 3, PR 3.2) ---

    #[test]
    fn has_snapshot_request_proto_roundtrip() {
        let req = HasSnapshotRequest {
            block_hash: prost::bytes::Bytes::from(vec![0x11; 32]),
        };
        let roundtripped = HasSnapshotRequest::from_proto(req.clone().to_proto());
        assert_eq!(roundtripped, req);
    }

    #[test]
    fn has_snapshot_proto_roundtrip() {
        let resp = HasSnapshot {
            block_hash: prost::bytes::Bytes::from(vec![0x11; 32]),
            merkle_root: prost::bytes::Bytes::from(vec![0x22; 32]),
            chunk_count: 5,
        };
        let roundtripped = HasSnapshot::from_proto(resp.clone().to_proto());
        assert_eq!(roundtripped, resp);
    }

    #[test]
    fn casper_message_from_has_snapshot_request() {
        let proto = HasSnapshotRequestProto {
            block_hash: prost::bytes::Bytes::from(vec![0x11; 32]),
        };
        let msg = CasperMessage::from_has_snapshot_request(proto.clone());
        match msg {
            CasperMessage::HasSnapshotRequest(inner) => {
                assert_eq!(inner.block_hash, proto.block_hash);
            }
            _ => panic!("expected HasSnapshotRequest variant"),
        }
    }

    #[test]
    fn casper_message_from_has_snapshot() {
        let proto = HasSnapshotProto {
            block_hash: prost::bytes::Bytes::from(vec![0x11; 32]),
            merkle_root: prost::bytes::Bytes::from(vec![0x22; 32]),
            chunk_count: 7,
        };
        let msg = CasperMessage::from_has_snapshot(proto.clone());
        match msg {
            CasperMessage::HasSnapshot(inner) => {
                assert_eq!(inner.block_hash, proto.block_hash);
                assert_eq!(inner.merkle_root, proto.merkle_root);
                assert_eq!(inner.chunk_count, proto.chunk_count);
            }
            _ => panic!("expected HasSnapshot variant"),
        }
    }

    // --- WAL payload fetch roundtrips (Wave 3, PR 3.3) ---------

    #[test]
    fn get_wal_payload_request_proto_roundtrip() {
        let req = GetWalPayloadRequest {
            payload_hash: prost::bytes::Bytes::from(vec![0xAB; 32]),
        };
        let roundtripped = GetWalPayloadRequest::from_proto(req.clone().to_proto());
        assert_eq!(roundtripped, req);
    }

    #[test]
    fn wal_payload_response_proto_roundtrip() {
        let resp = WalPayloadResponse {
            payload_hash: prost::bytes::Bytes::from(vec![0xAB; 32]),
            payload_bytes: prost::bytes::Bytes::from(vec![0xCD; 1024]),
        };
        let roundtripped = WalPayloadResponse::from_proto(resp.clone().to_proto());
        assert_eq!(roundtripped, resp);
    }

    #[test]
    fn casper_message_from_get_wal_payload_request() {
        let proto = GetWalPayloadRequestProto {
            payload_hash: prost::bytes::Bytes::from(vec![0xAB; 32]),
        };
        let msg = CasperMessage::from_get_wal_payload_request(proto.clone());
        match msg {
            CasperMessage::GetWalPayloadRequest(inner) => {
                assert_eq!(inner.payload_hash, proto.payload_hash);
            }
            _ => panic!("expected GetWalPayloadRequest variant"),
        }
    }

    #[test]
    fn casper_message_from_wal_payload_response() {
        let proto = WalPayloadResponseProto {
            payload_hash: prost::bytes::Bytes::from(vec![0xAB; 32]),
            payload_bytes: prost::bytes::Bytes::from(vec![0xCD; 256]),
        };
        let msg = CasperMessage::from_wal_payload_response(proto.clone());
        match msg {
            CasperMessage::WalPayloadResponse(inner) => {
                assert_eq!(inner.payload_hash, proto.payload_hash);
                assert_eq!(inner.payload_bytes, proto.payload_bytes);
            }
            _ => panic!("expected WalPayloadResponse variant"),
        }
    }

    // --- HasWalPayload lookup pair roundtrips (Wave 3, PR 3.4) ---

    #[test]
    fn has_wal_payload_request_proto_roundtrip() {
        let req = HasWalPayloadRequest {
            payload_hash: prost::bytes::Bytes::from(vec![0xAB; 32]),
        };
        let roundtripped = HasWalPayloadRequest::from_proto(req.clone().to_proto());
        assert_eq!(roundtripped, req);
    }

    #[test]
    fn has_wal_payload_proto_roundtrip() {
        let resp = HasWalPayload {
            payload_hash: prost::bytes::Bytes::from(vec![0xAB; 32]),
            payload_size: 2048,
        };
        let roundtripped = HasWalPayload::from_proto(resp.clone().to_proto());
        assert_eq!(roundtripped, resp);
    }

    #[test]
    fn casper_message_from_has_wal_payload_request() {
        let proto = HasWalPayloadRequestProto {
            payload_hash: prost::bytes::Bytes::from(vec![0xAB; 32]),
        };
        let msg = CasperMessage::from_has_wal_payload_request(proto.clone());
        match msg {
            CasperMessage::HasWalPayloadRequest(inner) => {
                assert_eq!(inner.payload_hash, proto.payload_hash);
            }
            _ => panic!("expected HasWalPayloadRequest variant"),
        }
    }

    #[test]
    fn casper_message_from_has_wal_payload() {
        let proto = HasWalPayloadProto {
            payload_hash: prost::bytes::Bytes::from(vec![0xAB; 32]),
            payload_size: 7,
        };
        let msg = CasperMessage::from_has_wal_payload(proto.clone());
        match msg {
            CasperMessage::HasWalPayload(inner) => {
                assert_eq!(inner.payload_hash, proto.payload_hash);
                assert_eq!(inner.payload_size, proto.payload_size);
            }
            _ => panic!("expected HasWalPayload variant"),
        }
    }
}
