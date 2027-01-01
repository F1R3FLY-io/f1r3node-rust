// See casper/src/main/scala/coop/rchain/casper/BlockStatus.scala

use models::rust::block_hash::BlockHash;
use shared::rust::store::key_value_store::{KvStoreError, MissingBlockContext};

use super::errors::CasperError;

/// Represents the status of a block in the system
#[derive(Debug, Clone)]
pub enum BlockStatus {
    Valid(ValidBlock),
    Error(BlockError),
}

/// Represents a valid block
#[derive(Debug, Clone, PartialEq)]
pub enum ValidBlock {
    Valid,
}

/// Represents an error with a block
#[derive(Debug, Clone, PartialEq)]
pub enum BlockError {
    Processed,
    CasperIsBusy,
    /// Dependencies were not ready when the block arrived — established before
    /// validation, and the block is already buffered against them.
    MissingBlocks,
    /// Validation could not reach a verdict: it needed the named block and this
    /// node does not hold it. NOT a judgement of the block — a node restored
    /// from a sync anchor legitimately lacks history its peers have, and the
    /// only correct response is to fetch the named block and try again.
    Undecidable(BlockHash, MissingBlockContext),
    /// Flow signal, not a verdict: the block is settled history below this
    /// node's sync anchor and was admitted hash-checked and unjudged — the
    /// same door LFS restore used. See block ingest's `Validation::admit_settled`.
    AdmittedSettled,
    /// Validation could not reach a verdict: replay needed the named state
    /// root and this node does not hold it. The state twin of
    /// [`BlockError::Undecidable`] — a statement about this node's sync,
    /// never about the block — and the response is the same: fetch the
    /// artifact (via the state requester) and try again.
    AwaitingState(rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash),
    BlockException(CasperError),
    Invalid(InvalidBlock),
}

impl BlockError {
    /// Classify an error raised during validation.
    ///
    /// `BlockException` is converted to `InvalidTransaction` downstream, which
    /// `is_slashable`, so anything folded into it becomes evidence against the
    /// block's proposer. A block this node does not hold says nothing about the
    /// proposer and must stay distinguishable.
    pub fn from_validation_error(error: CasperError) -> Self {
        use rholang::rust::interpreter::errors::InterpreterError;
        use rspace_plus_plus::rspace::errors::{
            HistoryError, RSpaceError, RadixTreeError, RootError,
        };

        match error {
            CasperError::BlockNotHeld(hash, context) => BlockError::Undecidable(hash, context),
            // The state twin: a replay that needed a root this node never
            // fetched. The chain is fully typed from rspace up, so absence
            // keeps its name without a string search.
            CasperError::InterpreterError(InterpreterError::RSpaceError(
                RSpaceError::HistoryError(HistoryError::RootError(RootError::RootNotFound(root))),
            )) => BlockError::AwaitingState(root),
            // Issue #1304: a direct `get_history_reader` failure on a block's
            // pre-state hash from the merging path — `create_event_log_index`
            // was pre-#1304 calling `unwrap`, which panicked for up to an hour
            // per block. Not nested through the interpreter: the merging
            // code opens the reader itself, so the error arrives wrapped in
            // `CasperError::HistoryError` directly.
            CasperError::HistoryError(HistoryError::RootError(RootError::RootNotFound(root))) => {
                BlockError::AwaitingState(root)
            }
            // Issue #1157: a mid-walk missing trie node — the root was held
            // long enough for the walk to start, then a reference into a
            // subtree the retention sweep had already deleted. Classifies
            // like `RootNotFound`: a statement about this node's history,
            // not about the block. Pre-#1157 this propagated as
            // `BlockException` → `InvalidTransaction` (slashable), minting
            // evidence against the proposer of a block whose state this
            // node had GC'd. Both nesting depths appear in the wild — the
            // walk can descend through either `HistoryError` or straight
            // into `RadixTreeError` depending on the call site. Issue #1304
            // adds the direct `CasperError::HistoryError` wrap for the same
            // reason as the `RootNotFound` arm above.
            CasperError::InterpreterError(InterpreterError::RSpaceError(
                RSpaceError::HistoryError(HistoryError::RadixTreeError(
                    RadixTreeError::MissingNode { ptr },
                )),
            ))
            | CasperError::InterpreterError(InterpreterError::RSpaceError(
                RSpaceError::RadixTreeError(RadixTreeError::MissingNode { ptr }),
            ))
            | CasperError::HistoryError(HistoryError::RadixTreeError(
                RadixTreeError::MissingNode { ptr },
            )) => BlockError::AwaitingState(ptr),
            other => BlockError::BlockException(other),
        }
    }
}

/// Represents an invalid block
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum InvalidBlock {
    // AdmissibleEquivocation are blocks that would create an equivocation but are
    // pulled in through a justification of another block
    AdmissibleEquivocation,
    // IgnorableEquivocation: an equivocating block that was not requested as a
    // dependency. Slashable — the dispatcher stores it with its sibling, the
    // pair a proposer slashes with.
    IgnorableEquivocation,

    InvalidFormat,
    InvalidSignature,
    InvalidSender,
    InvalidVersion,
    InvalidTimestamp,

    DeployNotSigned,
    InvalidBlockNumber,
    InvalidRepeatDeploy,
    InvalidParents,
    // InvalidJustifications: the block cites an equivocation whose contents
    // are invalid.
    InvalidJustifications,
    InvalidFollows,
    InvalidSequenceNumber,
    InvalidShardId,
    // InvalidChainId: the block names a chain other than this node's genesis.
    InvalidChainId,
    JustificationRegression,
    NeglectedEquivocation,
    InvalidTransaction,
    InvalidBondsCache,
    // InvalidFloor: the floor or frontier the block commits is not the one its
    // parents and justifications derive.
    InvalidFloor,
    // InvalidStatement: a statement the block's finalized floor does not
    // support (`committee_handoff::validate_statements`).
    InvalidStatement,
    InvalidBlockHash,
    // UnauthorizedSlashDeploy: a block carries a `Slash` system deploy whose
    // evidence proves no equivocation on this shard and chain, whose offender
    // is unbonded or slashed twice, or whose issuer is not the block's sender
    // (`slashing_authorization::validate_received_slash_deploys`).
    UnauthorizedSlashDeploy,
    InvalidRejectedDeploy,
    // PrematureDeployRetry: a rejected sig re-included before its latest
    // kept rejection settled into the block's frozen floor closure.
    // Raised by `Validate::repeat_deploy`'s gated recovery exemption.
    PrematureDeployRetry,
    ContainsExpiredDeploy,
    ContainsTimeExpiredDeploy,
    ContainsFutureDeploy,
    NotOfInterest,
    LowDeployCost,
    // ExcessivePhloLimit: a user deploy declares a phlo limit above the
    // chain's max-phlo-limit.
    ExcessivePhloLimit,
    InvalidDeployCost,
}

impl BlockStatus {
    pub fn valid() -> ValidBlock { ValidBlock::Valid }

    pub fn processed() -> BlockError { BlockError::Processed }

    pub fn casper_is_busy() -> BlockError { BlockError::CasperIsBusy }

    pub fn missing_blocks() -> BlockError { BlockError::MissingBlocks }

    pub fn admissible_equivocation() -> BlockError {
        BlockError::Invalid(InvalidBlock::AdmissibleEquivocation)
    }

    pub fn ignorable_equivocation() -> BlockError {
        BlockError::Invalid(InvalidBlock::IgnorableEquivocation)
    }

    pub fn invalid_format() -> BlockError { BlockError::Invalid(InvalidBlock::InvalidFormat) }

    pub fn invalid_signature() -> BlockError { BlockError::Invalid(InvalidBlock::InvalidSignature) }

    pub fn invalid_sender() -> BlockError { BlockError::Invalid(InvalidBlock::InvalidSender) }

    pub fn invalid_version() -> BlockError { BlockError::Invalid(InvalidBlock::InvalidVersion) }

    pub fn invalid_timestamp() -> BlockError { BlockError::Invalid(InvalidBlock::InvalidTimestamp) }

    pub fn deploy_not_signed() -> BlockError { BlockError::Invalid(InvalidBlock::DeployNotSigned) }

    pub fn invalid_block_number() -> BlockError {
        BlockError::Invalid(InvalidBlock::InvalidBlockNumber)
    }

    pub fn invalid_repeat_deploy() -> BlockError {
        BlockError::Invalid(InvalidBlock::InvalidRepeatDeploy)
    }

    pub fn invalid_parents() -> BlockError { BlockError::Invalid(InvalidBlock::InvalidParents) }

    pub fn invalid_follows() -> BlockError { BlockError::Invalid(InvalidBlock::InvalidFollows) }

    pub fn invalid_sequence_number() -> BlockError {
        BlockError::Invalid(InvalidBlock::InvalidSequenceNumber)
    }

    pub fn invalid_shard_id() -> BlockError { BlockError::Invalid(InvalidBlock::InvalidShardId) }

    pub fn invalid_chain_id() -> BlockError { BlockError::Invalid(InvalidBlock::InvalidChainId) }

    pub fn justification_regression() -> BlockError {
        BlockError::Invalid(InvalidBlock::JustificationRegression)
    }

    pub fn neglected_equivocation() -> BlockError {
        BlockError::Invalid(InvalidBlock::NeglectedEquivocation)
    }

    pub fn invalid_transaction() -> BlockError {
        BlockError::Invalid(InvalidBlock::InvalidTransaction)
    }

    pub fn invalid_bonds_cache() -> BlockError {
        BlockError::Invalid(InvalidBlock::InvalidBondsCache)
    }

    pub fn invalid_block_hash() -> BlockError {
        BlockError::Invalid(InvalidBlock::InvalidBlockHash)
    }

    pub fn unauthorized_slash_deploy() -> BlockError {
        BlockError::Invalid(InvalidBlock::UnauthorizedSlashDeploy)
    }

    pub fn invalid_rejected_deploy() -> BlockError {
        BlockError::Invalid(InvalidBlock::InvalidRejectedDeploy)
    }

    pub fn premature_deploy_retry() -> BlockError {
        BlockError::Invalid(InvalidBlock::PrematureDeployRetry)
    }

    pub fn contains_expired_deploy() -> BlockError {
        BlockError::Invalid(InvalidBlock::ContainsExpiredDeploy)
    }

    pub fn contains_time_expired_deploy() -> BlockError {
        BlockError::Invalid(InvalidBlock::ContainsTimeExpiredDeploy)
    }

    pub fn contains_future_deploy() -> BlockError {
        BlockError::Invalid(InvalidBlock::ContainsFutureDeploy)
    }

    pub fn not_of_interest() -> BlockError { BlockError::Invalid(InvalidBlock::NotOfInterest) }

    pub fn low_deploy_cost() -> BlockError { BlockError::Invalid(InvalidBlock::LowDeployCost) }

    pub fn is_in_dag(&self) -> bool {
        match self {
            BlockStatus::Valid(_) => true,
            BlockStatus::Error(BlockError::Invalid(_)) => true,
            _ => false,
        }
    }
}

impl InvalidBlock {
    pub fn is_slashable(&self) -> bool {
        // Exhaustive match (no catch-all). Adding a new `InvalidBlock`
        // variant without updating this function would silently default
        // to non-slashable under a `_ => false` wildcard; the explicit
        // enumeration forces a compiler error and a deliberate decision
        // about whether the new variant is slashable. This is the
        // future-correctness footgun protection T-9.3 depends on at the
        // dispatcher catch-all.
        // Slash evidence demands a fault every honest node attributes
        // identically from the signed block alone. Equivocation is the one
        // verdict with that property: two signed blocks at the same seq are
        // proof wherever they are examined, in any order. Every other verdict
        // is judged against the receiver's own state — its invalid records,
        // its parents' replay, its admission order
        // — so two honest nodes can disagree on it, and minting evidence
        // from it lets whoever shapes message delivery burn honest stake
        // (CI run 32588262605: JustificationRegression verdicts issued by
        // one mid-catch-up node, UnauthorizedSlashDeploy verdicts on the
        // resulting carriers, recursive evidence, FT −18.55 of honest
        // weight). A demoted verdict still drops the block — invalidity is
        // untouched; only the economic layer narrows to provable faults.
        match self {
            // The dispatcher stores a block with either verdict together
            // with its sibling: the evidence a slash carries.
            InvalidBlock::AdmissibleEquivocation | InvalidBlock::IgnorableEquivocation => true,

            // Non-slashable variants — listed explicitly so the compiler
            // catches new additions to the enum, forcing a deliberate
            // decision instead of a wildcard default.
            //   • InvalidFormat/Signature/Sender/Version/Timestamp: malformed
            //     wire data; the sender is not identifiable (Signature) or
            //     the sender's identity can't be verified (Sender).
            //   • JustificationRegression / UnauthorizedSlashDeploy /
            //     NeglectedEquivocation: judged against the receiver's own
            //     view of other blocks, not the signed block alone.
            //   • InvalidTransaction / InvalidBondsCache / InvalidFloor /
            //     InvalidStatement /
            //     InvalidParents /
            //     InvalidJustifications /
            //     InvalidFollows / InvalidRepeatDeploy / InvalidBlockNumber /
            //     InvalidSequenceNumber / InvalidShardId / InvalidBlockHash /
            //     DeployNotSigned / ContainsExpiredDeploy /
            //     ContainsTimeExpiredDeploy / ContainsFutureDeploy: judged
            //     against local replay state or dependency availability;
            //     several are admission-order-sensitive in practice.
            //     Individually provable ones can be promoted onto the
            //     slashable list once their checks are shown
            //     admission-order-free — demotion costs only economics,
            //     never validity.
            //   • InvalidRejectedDeploy: rejected-deploy tracking; not a
            //     consensus offense.
            //   • PrematureDeployRetry: a retry ahead of the gate. The gate
            //     is a pure function of the block, so every honest node
            //     declines the block identically — admission does all the
            //     enforcement, and a gate rule in its proving phase must
            //     never be able to burn honest stake through its own bugs.
            //   • InvalidChainId: a block of another chain; it says nothing
            //     about conduct on this one.
            //   • NotOfInterest: local node filtering decision.
            //   • LowDeployCost / ExcessivePhloLimit: per-deploy cost
            //     bounds; rejected at admission, not on-chain accountable.
            //   • InvalidDeployCost: a fee admission rule; the verdict does
            //     not authorize slashing.
            InvalidBlock::InvalidFormat
            | InvalidBlock::InvalidSignature
            | InvalidBlock::InvalidSender
            | InvalidBlock::InvalidVersion
            | InvalidBlock::InvalidTimestamp
            | InvalidBlock::DeployNotSigned
            | InvalidBlock::InvalidBlockNumber
            | InvalidBlock::InvalidRepeatDeploy
            | InvalidBlock::InvalidParents
            | InvalidBlock::InvalidJustifications
            | InvalidBlock::InvalidFollows
            | InvalidBlock::InvalidSequenceNumber
            | InvalidBlock::InvalidShardId
            | InvalidBlock::InvalidChainId
            | InvalidBlock::JustificationRegression
            | InvalidBlock::NeglectedEquivocation
            | InvalidBlock::InvalidTransaction
            | InvalidBlock::InvalidBondsCache
            | InvalidBlock::InvalidFloor
            | InvalidBlock::InvalidStatement
            | InvalidBlock::InvalidBlockHash
            | InvalidBlock::UnauthorizedSlashDeploy
            | InvalidBlock::ContainsExpiredDeploy
            | InvalidBlock::ContainsTimeExpiredDeploy
            | InvalidBlock::ContainsFutureDeploy
            | InvalidBlock::InvalidRejectedDeploy
            | InvalidBlock::PrematureDeployRetry
            | InvalidBlock::NotOfInterest
            | InvalidBlock::LowDeployCost
            | InvalidBlock::ExcessivePhloLimit
            | InvalidBlock::InvalidDeployCost => false,
        }
    }
}

/// A store error becoming a block verdict goes through the classifier like any
/// other. `CasperError::from` already turns a missing block into `BlockNotHeld`,
/// and wrapping that in `BlockException` directly — as this did — hands an
/// `InvalidTransaction` record to the proposer of a block this node simply
/// cannot read.
impl From<KvStoreError> for BlockError {
    fn from(error: KvStoreError) -> Self {
        BlockError::from_validation_error(CasperError::from(error))
    }
}

#[cfg(test)]
mod tests {
    use models::rust::block_hash::BlockHash;

    use super::*;

    /// Validation raises for two unrelated reasons, and only one of them is a
    /// statement about the block. A storage failure means this node is broken;
    /// a block it does not hold means its history is short, which is the normal
    /// condition of a node restored from a sync anchor. They must not share an
    /// outcome: `BlockException` is converted to `InvalidTransaction`, which is
    /// slashable, so folding the second into it mints evidence against an
    /// honest proposer for history this node never had.
    #[test]
    fn a_block_not_held_is_undecidable_not_an_exception() {
        let missing = BlockHash::from(b"not-held".to_vec());

        let undecidable = BlockError::from_validation_error(CasperError::BlockNotHeld(
            missing.clone(),
            MissingBlockContext::new("settled-lineage body read"),
        ));
        assert_eq!(
            undecidable,
            BlockError::Undecidable(
                missing,
                MissingBlockContext::new("settled-lineage body read"),
            ),
            "a block this node does not hold must carry through as Undecidable, naming \
             the block so the caller can fetch it"
        );

        let broken = BlockError::from_validation_error(CasperError::RuntimeError("disk".into()));
        assert!(
            matches!(broken, BlockError::BlockException(_)),
            "every other failure is still an exception; this must not become a \
             catch-all that swallows real storage faults"
        );
    }

    /// State absence is the second artifact class, and it must classify like
    /// the first. A replay that needs a root this node never fetched is a
    /// statement about this node's sync, not about the block: the block's
    /// parent was admitted as settled history with its bytes but not its
    /// state, every other node replays the same block cleanly, and the verdict
    /// this used to produce — InvalidTransaction, slashable — seeded a
    /// NeglectedInvalidBlock cascade that condemned ninety-one honest blocks
    /// from four false seeds. The chain arrives fully typed from rspace, so
    /// the classification is a match, not a string search.
    #[test]
    fn a_missing_state_root_is_awaiting_state_not_a_verdict() {
        use rholang::rust::interpreter::errors::InterpreterError;
        use rspace_plus_plus::rspace::errors::{HistoryError, RSpaceError, RootError};
        use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;

        let root = Blake2b256Hash::from_bytes(vec![0xAB; 32]);
        let chain = CasperError::InterpreterError(InterpreterError::RSpaceError(
            RSpaceError::HistoryError(HistoryError::RootError(RootError::RootNotFound(
                root.clone(),
            ))),
        ));

        assert_eq!(
            BlockError::from_validation_error(chain),
            BlockError::AwaitingState(root),
            "a root this node does not hold must classify as the absence of a verdict, \
             naming the root so the state requester can fetch it"
        );
    }

    /// Issue #1157: a mid-walk `MissingNode` is the second availability
    /// shape and must classify identically to `RootNotFound`. The root was
    /// held when the walk began, but the retention sweep raced ahead and
    /// deleted a subtree the walk later followed into — a statement about
    /// this node's history, not about the block. The pre-#1157 fall-through
    /// to `BlockException` produced `InvalidTransaction`, slashable, on a
    /// pure data-locality event.
    #[test]
    fn a_missing_trie_node_is_awaiting_state_not_a_verdict() {
        use rholang::rust::interpreter::errors::InterpreterError;
        use rspace_plus_plus::rspace::errors::{HistoryError, RSpaceError, RadixTreeError};
        use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;

        let ptr = Blake2b256Hash::from_bytes(vec![0xCD; 32]);

        // The deeper nesting — RSpaceError → HistoryError → RadixTreeError —
        // which is what a reset-and-replay path surfaces.
        let via_history = CasperError::InterpreterError(InterpreterError::RSpaceError(
            RSpaceError::HistoryError(HistoryError::RadixTreeError(RadixTreeError::MissingNode {
                ptr: ptr.clone(),
            })),
        ));
        assert_eq!(
            BlockError::from_validation_error(via_history),
            BlockError::AwaitingState(ptr.clone()),
            "a missing trie node encountered via the history path must carry its ptr \
             through as AwaitingState, so the state requester fetches and retries"
        );

        // The shallower nesting — RSpaceError → RadixTreeError — which is
        // what a direct radix-trie read (e.g. exporter / reporting) raises.
        let direct = CasperError::InterpreterError(InterpreterError::RSpaceError(
            RSpaceError::RadixTreeError(RadixTreeError::MissingNode { ptr: ptr.clone() }),
        ));
        assert_eq!(
            BlockError::from_validation_error(direct),
            BlockError::AwaitingState(ptr),
            "the direct nesting must classify identically; the sweep race is the same \
             condition regardless of which call site walked into it"
        );
    }

    /// Issue #1304: the merging path (`create_event_log_index`) opens a
    /// history reader directly on a block's pre-state and propagates the
    /// failure as `CasperError::HistoryError` — one level above the
    /// `InterpreterError::RSpaceError` nesting that replay produces.
    /// `BlockError::from_validation_error` must classify both `RootNotFound`
    /// and `MissingNode` at that outer level as `AwaitingState`, or the
    /// post-#1304 propagation returns straight to `BlockException` and the
    /// panic retry loop comes back (just without the panic).
    #[test]
    fn a_direct_history_root_not_found_is_awaiting_state_not_a_verdict() {
        use rspace_plus_plus::rspace::errors::{HistoryError, RootError};
        use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;

        let root = Blake2b256Hash::from_bytes(vec![0xAB; 32]);
        let direct = CasperError::HistoryError(HistoryError::RootError(RootError::RootNotFound(
            root.clone(),
        )));
        assert_eq!(
            BlockError::from_validation_error(direct),
            BlockError::AwaitingState(root),
            "a `RootNotFound` raised from the merging path must carry through as \
             AwaitingState — the pre-state was pruned, not a verdict on the block"
        );
    }

    #[test]
    fn a_direct_history_missing_node_is_awaiting_state_not_a_verdict() {
        use rspace_plus_plus::rspace::errors::{HistoryError, RadixTreeError};
        use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;

        let ptr = Blake2b256Hash::from_bytes(vec![0xCD; 32]);
        let direct =
            CasperError::HistoryError(HistoryError::RadixTreeError(RadixTreeError::MissingNode {
                ptr: ptr.clone(),
            }));
        assert_eq!(
            BlockError::from_validation_error(direct),
            BlockError::AwaitingState(ptr),
            "a mid-walk `MissingNode` raised from the merging path must carry through \
             as AwaitingState; same sweep race, same deferral"
        );
    }
}

#[cfg(test)]
mod floor_data_tests {
    use models::rust::block_hash::BlockHash;

    use super::*;

    /// A floor derivation that dies on a block this node does not hold is an
    /// availability event, never block invalidity: the store error carries
    /// its name through `CasperError::BlockNotHeld` to `Undecidable`, so the
    /// caller defers and fetches instead of recording a verdict.
    #[test]
    fn missing_floor_data_is_not_block_invalidity() {
        let missing = BlockHash::from(vec![0xAB; 32]);
        let status = BlockError::from(KvStoreError::MissingBlock {
            hash: missing.clone(),
            context: shared::rust::store::key_value_store::MissingBlockContext::new(
                "floor derivation",
            ),
        });

        assert_eq!(
            status,
            BlockError::Undecidable(missing, MissingBlockContext::new("floor derivation"))
        );
        assert!(!matches!(status, BlockError::Invalid(_)));
    }
}
