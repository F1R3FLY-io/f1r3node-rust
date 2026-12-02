/* RSpace Error */

use shared::rust::store::key_value_store::KvStoreError;

#[derive(Debug, Clone, PartialEq)]
pub enum RSpaceError {
    // Changed by the ca-canary merge of 2026-11-25: dev 102a6555d adds
    // `OutOfPhlogistons` below, so the branch variant of the same name is
    // removed and the branch uses the one variant of dev.
    // OutOfPhlogistons,
    /// Added by DR-113: a native charge exceeds the signed phlo limit.
    SignedLimitExhausted,
    InterpreterError(String),
    OutOfPhlogistons,
    NestingLimitExceeded {
        limit: usize,
    },
    HistoryError(HistoryError),
    RadixTreeError(RadixTreeError),
    KvStoreError(KvStoreError),
    BugFoundError(String),
    ReportingError(String),
    /// Replay finished with recorded COMM events still unconsumed. Classified
    /// by its own variant rather than by message text so consumers can
    /// decide on the condition instead of parsing prose: a replay that
    /// legitimately failed is allowed to leave entries behind, and that
    /// distinction previously depended on a substring match.
    UnusedCommEvent {
        leftover_count: usize,
        leftover: Vec<String>,
    },
    /// Added by G3 (DR-135): the owner of a new datum or continuation cannot
    /// pay for its introduction (R8). The operation stores nothing.
    IntroductionRefused,
    /// Added by G3 (DR-135): an owner of a matched tuple cannot pay for the
    /// COMM (R5). The tuple stays stored.
    CommRefused,
    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5;
    /// S5a): an event of the run does not fit the evidence limits, so the
    /// run fails with the event named in its recording.
    RecordingLimitExceeded,
}

impl std::fmt::Display for RSpaceError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            // Changed by the ca-canary merge of 2026-11-25: dev 102a6555d
            // displays the variant below.
            // RSpaceError::OutOfPhlogistons => write!(f, "Out of phlogistons"),
            RSpaceError::SignedLimitExhausted => write!(f, "Signed phlo limit exhausted"),
            RSpaceError::InterpreterError(err) => write!(f, "Interpreter Error: {}", err),
            RSpaceError::OutOfPhlogistons => write!(f, "Computation ran out of phlogistons."),
            RSpaceError::NestingLimitExceeded { limit } => {
                write!(f, "Nesting is deeper than the limit of {}.", limit)
            }
            RSpaceError::HistoryError(err) => write!(f, "History Error: {}", err),
            RSpaceError::RadixTreeError(err) => write!(f, "Radix Tree Error: {}", err),
            RSpaceError::KvStoreError(err) => write!(f, "Key Value Store Error: {}", err),
            RSpaceError::BugFoundError(err) => write!(f, "RSpace Bug Found Error: {}", err),
            RSpaceError::ReportingError(err) => write!(f, "Reporting Error: {}", err),
            RSpaceError::UnusedCommEvent {
                leftover_count,
                leftover,
            } => write!(
                f,
                "Unused COMM event: replayData multimap has {} elements left; leftover={:?}",
                leftover_count, leftover
            ),
            // Added by G3 (DR-135).
            RSpaceError::IntroductionRefused => {
                write!(f, "Introduction refused: its owner cannot pay")
            }
            // Added by G3 (DR-135).
            RSpaceError::CommRefused => write!(f, "COMM refused: an owner cannot pay"),
            // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a).
            RSpaceError::RecordingLimitExceeded => {
                write!(f, "An event of the run exceeds its evidence limits")
            }
        }
    }
}

impl From<RadixTreeError> for RSpaceError {
    fn from(error: RadixTreeError) -> Self { RSpaceError::RadixTreeError(error) }
}

impl From<KvStoreError> for RSpaceError {
    fn from(error: KvStoreError) -> Self { RSpaceError::KvStoreError(error) }
}

impl From<HistoryError> for RSpaceError {
    fn from(error: HistoryError) -> Self { RSpaceError::HistoryError(error) }
}

/* History Error */

#[derive(Debug, Clone, PartialEq)]
pub enum HistoryError {
    ActionError(String),
    RadixTreeError(RadixTreeError),
    KvStoreError(KvStoreError),
    RootError(RootError),
    MergeError(String),
}

impl std::fmt::Display for HistoryError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            HistoryError::ActionError(err) => write!(f, "Actions Error: {}", err),
            HistoryError::RadixTreeError(err) => write!(f, "Radix Tree Error: {}", err),
            HistoryError::KvStoreError(err) => write!(f, "Key Value Store Error: {}", err),
            HistoryError::RootError(err) => write!(f, "Root Error: {}", err),
            HistoryError::MergeError(err) => write!(f, "Merge Error: {}", err),
        }
    }
}

impl From<RadixTreeError> for HistoryError {
    fn from(error: RadixTreeError) -> Self { HistoryError::RadixTreeError(error) }
}

impl From<KvStoreError> for HistoryError {
    fn from(error: KvStoreError) -> Self { HistoryError::KvStoreError(error) }
}

impl From<RootError> for HistoryError {
    fn from(error: RootError) -> Self { HistoryError::RootError(error) }
}

/* History Repository Error */

#[derive(Debug)]
pub enum HistoryRepositoryError {
    RootError(RootError),
    HistoryError(HistoryError),
}

impl std::fmt::Display for HistoryRepositoryError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            HistoryRepositoryError::RootError(err) => write!(f, "Root Error: {}", err),
            HistoryRepositoryError::HistoryError(err) => write!(f, "History Error: {}", err),
        }
    }
}

impl From<RootError> for HistoryRepositoryError {
    fn from(error: RootError) -> Self { HistoryRepositoryError::RootError(error) }
}

impl From<HistoryError> for HistoryRepositoryError {
    fn from(error: HistoryError) -> Self { HistoryRepositoryError::HistoryError(error) }
}

/* Radix Tree Error */

#[derive(Debug, Clone, PartialEq)]
pub enum RadixTreeError {
    KeyNotFound(String),
    KvStoreError(KvStoreError),
    PrefixError(String),
    CollisionError(String),
    SerializationError(String),
    /// A trie node whose hash is referenced by an in-walk `NodePtr` is not
    /// held in the underlying store. Carried typed so callers that walk from
    /// a retention-pruned root (block-report replay, `exploratory-deploy`,
    /// `get-data-at-par`, merge of a sibling below the state floor) can
    /// surface a precise "pruned subtree" answer to their own callers
    /// instead of panicking. Before issue #923 Option D this path used an
    /// `assert!` in `radix_tree.rs::load_node_arc`; the assert crashed the
    /// node when a sweep raced a new write.
    MissingNode {
        ptr: crate::rspace::hashing::blake2b256_hash::Blake2b256Hash,
    },
}

impl std::fmt::Display for RadixTreeError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            RadixTreeError::KeyNotFound(err) => write!(f, "Key Not Found Error: {}", err),
            RadixTreeError::KvStoreError(err) => write!(f, "Key Value Store Error: {}", err),
            RadixTreeError::PrefixError(err) => write!(f, "Prefix Error: {}", err),
            RadixTreeError::CollisionError(err) => write!(f, "Collision Error: {}", err),
            RadixTreeError::SerializationError(err) => write!(f, "Serialization Error: {}", err),
            RadixTreeError::MissingNode { ptr } => {
                write!(f, "Missing trie node: ptr={}", hex::encode(ptr.bytes()))
            }
        }
    }
}

impl From<KvStoreError> for RadixTreeError {
    fn from(error: KvStoreError) -> Self { RadixTreeError::KvStoreError(error) }
}

/* Root Error */

#[derive(Debug, Clone, PartialEq)]
pub enum RootError {
    KvStoreError(String),
    UnknownRootError(String),
    /// A specific root the store does not hold, carried typed so a caller can
    /// fetch it from peers. Distinct from [`RootError::UnknownRootError`],
    /// which reports storewide conditions in prose: this one names an artifact
    /// that exists elsewhere and is absent here — a fact about this node's
    /// sync, and the only RootError a validator may answer with "ask me later".
    RootNotFound(crate::rspace::hashing::blake2b256_hash::Blake2b256Hash),
}

impl std::fmt::Display for RootError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            RootError::KvStoreError(err) => write!(f, "Key Value Store Error: {}", err),
            RootError::UnknownRootError(err) => write!(f, "Unknown root: {}", err),
            // Renders identically to the prose variant it replaced at the
            // validate-and-set site, so log greps and harness scans carry over.
            RootError::RootNotFound(root) => write!(f, "Unknown root: unknown root: {}", root),
        }
    }
}

impl From<KvStoreError> for RootError {
    fn from(error: KvStoreError) -> Self { RootError::KvStoreError(error.to_string()) }
}
