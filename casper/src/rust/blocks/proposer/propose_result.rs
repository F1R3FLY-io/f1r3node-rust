// See casper/src/main/scala/coop/rchain/casper/blocks/proposer/ProposeResult.scala

use std::fmt;

use models::rust::casper::protocol::casper_message::BlockMessage;
use prost::bytes::Bytes;
use shared::rust::shared::f1r3fly_event::DeployAdmission;
use uuid::Uuid;

use crate::rust::block_status::{InvalidBlock, ValidBlock};

/// Propose ID type
pub type ProposeID = Uuid;

/// Result of a block proposal attempt
#[derive(Debug, Clone)]
pub struct ProposeResult {
    pub propose_status: ProposeStatus,
}

/// Status of a block proposal
#[derive(Debug, Clone)]
pub enum ProposeStatus {
    Success(ProposeSuccess),
    Failure(ProposeFailure),
}

/// Successful proposal
#[derive(Debug, Clone)]
pub struct ProposeSuccess {
    pub result: ValidBlock,
}

/// Failed proposal
#[derive(Debug, Clone)]
pub enum ProposeFailure {
    NoNewDeploys,
    SelfValidationSkipped(InvalidBlock),
    BugError,
    /// The propose walk needed a block this node does not hold. This is
    /// availability, not a bug: the proposer requests the named block from
    /// peers and the heartbeat retries at normal cadence (no backoff
    /// escalation) until the gap heals.
    MissingBlock(Bytes),
    /// The merge would exceed the floor-distance cap and no single-parent
    /// witness could be built. A hold until finality advances, not a bug: the
    /// heartbeat retries at normal cadence.
    FloorDistanceHold,
    CheckConstraintsFailure(CheckProposeConstraintsFailure),
}

/// Check constraints result
#[derive(Debug, Clone)]
pub enum CheckProposeConstraintsResult {
    Success,
    Failure(CheckProposeConstraintsFailure),
}

/// Constraints check failure
#[derive(Debug, Clone)]
pub enum CheckProposeConstraintsFailure {
    NotBonded,
    NotEnoughNewBlocks,
    TooFarAheadOfLastFinalized,
    /// This node's history does not reach far enough to build a snapshot, so
    /// there is nothing to propose from. Distinct from the constraints above:
    /// those are decided FROM a snapshot, and this one is why there isn't one.
    HistoryIncomplete,
    /// A finality quorum of the stake has signed blocks at or above
    /// `network_height`, more than the parent depth above `local_tip`: a block
    /// built here could not be cited from there.
    BehindNetwork {
        local_tip: i64,
        network_height: i64,
    },
}

/// Block creator result
#[derive(Debug, Clone)]
pub enum BlockCreatorResult {
    NoNewDeploys,
    /// The created block together with the pre- and post-state hashes that were computed
    /// during `compute_deploys_checkpoint`. Carrying these hashes avoids re-running the
    /// expensive checkpoint replay during self-validation. The admission says how the
    /// block took fresh user deploys; `None` when it selected none.
    Created(BlockMessage, Bytes, Bytes, Option<DeployAdmission>),
}

impl CheckProposeConstraintsResult {
    pub fn success() -> Self { CheckProposeConstraintsResult::Success }

    pub fn not_bonded() -> Self {
        CheckProposeConstraintsResult::Failure(CheckProposeConstraintsFailure::NotBonded)
    }

    pub fn not_enough_new_block() -> Self {
        CheckProposeConstraintsResult::Failure(CheckProposeConstraintsFailure::NotEnoughNewBlocks)
    }

    pub fn too_far_ahead_of_last_finalized() -> Self {
        CheckProposeConstraintsResult::Failure(
            CheckProposeConstraintsFailure::TooFarAheadOfLastFinalized,
        )
    }

    pub fn history_incomplete() -> Self {
        CheckProposeConstraintsResult::Failure(CheckProposeConstraintsFailure::HistoryIncomplete)
    }
}

impl ProposeResult {
    pub fn no_new_deploys() -> Self {
        ProposeResult {
            propose_status: ProposeStatus::Failure(ProposeFailure::NoNewDeploys),
        }
    }

    pub fn not_bonded() -> Self {
        ProposeResult {
            propose_status: ProposeStatus::Failure(ProposeFailure::CheckConstraintsFailure(
                CheckProposeConstraintsFailure::NotBonded,
            )),
        }
    }

    pub fn not_enough_blocks() -> Self {
        ProposeResult {
            propose_status: ProposeStatus::Failure(ProposeFailure::CheckConstraintsFailure(
                CheckProposeConstraintsFailure::NotEnoughNewBlocks,
            )),
        }
    }

    pub fn too_far_ahead_of_last_finalized() -> Self {
        ProposeResult {
            propose_status: ProposeStatus::Failure(ProposeFailure::CheckConstraintsFailure(
                CheckProposeConstraintsFailure::TooFarAheadOfLastFinalized,
            )),
        }
    }

    pub fn success(status: ValidBlock) -> Self {
        ProposeResult {
            propose_status: ProposeStatus::Success(ProposeSuccess { result: status }),
        }
    }

    pub fn failure(status: ProposeFailure) -> Self {
        ProposeResult {
            propose_status: ProposeStatus::Failure(status),
        }
    }

    pub fn is_no_new_deploys(&self) -> bool {
        matches!(
            self.propose_status,
            ProposeStatus::Failure(ProposeFailure::NoNewDeploys)
        )
    }

    pub fn is_self_validation_skipped(&self) -> bool {
        matches!(
            self.propose_status,
            ProposeStatus::Failure(ProposeFailure::SelfValidationSkipped(_))
        )
    }

    pub fn is_not_bonded(&self) -> bool {
        matches!(
            self.propose_status,
            ProposeStatus::Failure(ProposeFailure::CheckConstraintsFailure(
                CheckProposeConstraintsFailure::NotBonded
            ))
        )
    }

    pub fn is_history_incomplete(&self) -> bool {
        matches!(
            self.propose_status,
            ProposeStatus::Failure(ProposeFailure::CheckConstraintsFailure(
                CheckProposeConstraintsFailure::HistoryIncomplete
            ))
        )
    }

    pub fn is_behind_network(&self) -> bool {
        matches!(
            self.propose_status,
            ProposeStatus::Failure(ProposeFailure::CheckConstraintsFailure(
                CheckProposeConstraintsFailure::BehindNetwork { .. }
            ))
        )
    }
}

impl BlockCreatorResult {
    pub fn no_new_deploys() -> Self { BlockCreatorResult::NoNewDeploys }
}

impl fmt::Display for ProposeStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProposeStatus::Success(r) => write!(f, "Propose succeed: {:?}", r.result),
            ProposeStatus::Failure(failure) => match failure {
                ProposeFailure::NoNewDeploys => write!(f, "Proposal failed: NoNewDeploys. No unprocessed deploys in pool. If you just deployed, the deploy may have already been included by the auto-proposer."),
                ProposeFailure::SelfValidationSkipped(reason) => write!(
                    f,
                    "Proposal skipped: the new block failed self-validation with {:?}; \
                     the next proposal is built from a new snapshot",
                    reason
                ),
                ProposeFailure::BugError => write!(f, "Proposal failed: BugError"),
                ProposeFailure::MissingBlock(hash) => write!(
                    f,
                    "Proposal failed: MissingBlock {} — requested from peers, retrying",
                    hex::encode(&hash[..hash.len().min(8)])
                ),
                ProposeFailure::FloorDistanceHold => write!(
                    f,
                    "Proposal held: the merge exceeds the floor-distance cap and no witness \
                     block could be built; retrying once finality advances"
                ),
                ProposeFailure::CheckConstraintsFailure(check_failure) => match check_failure {
                    CheckProposeConstraintsFailure::NotBonded => {
                        write!(f, "Proposal failed: validator is not bonded")
                    }
                    CheckProposeConstraintsFailure::NotEnoughNewBlocks => {
                        write!(
                            f,
                            "Proposal failed: Must wait for more blocks from other validators"
                        )
                    }
                    CheckProposeConstraintsFailure::TooFarAheadOfLastFinalized => {
                        write!(
                            f,
                            "Proposal failed: too far ahead of the last finalized block"
                        )
                    }
                    CheckProposeConstraintsFailure::HistoryIncomplete => {
                        write!(
                            f,
                            "Proposal failed: this node's history does not reach far enough to \
                             build a snapshot; it is still catching up"
                        )
                    }
                    CheckProposeConstraintsFailure::BehindNetwork {
                        local_tip,
                        network_height,
                    } => {
                        write!(
                            f,
                            "Proposal held: this node's DAG ends at height {local_tip} while \
                             a finality quorum of the stake has signed blocks at height \
                             {network_height}; it is still catching up"
                        )
                    }
                },
            },
        }
    }
}
