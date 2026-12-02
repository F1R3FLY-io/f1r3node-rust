//! The errors of the Reified RSpaces reducer hooks.
//!
//! P2 added the first four variants. P4 adds the reducer-level codes of the P4 design C.10
//! and of readiness review §4. The space-level codes are in `spaces::errors::SpaceError`.

use models::rust::reified::encoding::ReifiedDecodeError;

use crate::rust::interpreter::errors::InterpreterError;

/// A Reified construct that the reducer rejects. The deploy fails closed with
/// `InterpreterError::ReduceError("reified:<Code>: …")`.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ReifiedReduceError {
    #[error("{0}")]
    Malformed(ReifiedDecodeError),
    #[error("a send to this channel takes no params")]
    ParamsUnsupported,
    #[error("a receive from this channel takes no query")]
    QuerySpecUnsupported,
    /// A persistent send to a factory channel `[0xE0, 0x00..=0x20]` (A21).
    #[error("a persistent send to a space factory aborts")]
    PersistentFactoryCall,
    /// A persistent send to a space handle `H(sid)` or `h(sid)` (A21).
    #[error("a persistent send to a space handle aborts")]
    PersistentHandleCall,
    /// A persistent send to another op channel that takes calls (readiness review §4).
    #[error("a persistent send to a Reified system channel aborts")]
    PersistentOpCall,
    /// A persistent send to a matcher capability `X` or a body capability `B` of a translated
    /// receive (P8, design v2 A13), as A21 aborts one to a handle.
    #[error("a persistent send to a Reified capability aborts")]
    PersistentCapabilityCall,
    /// A persistent send on a space that a user agent implements (P8, design v2 TS-3).
    #[error("a persistent send on a space that a user agent implements aborts")]
    PersistentSendOnAgentSpace,
    /// A send with params on a space that a user agent implements (P8, design v2 TS-3).
    #[error("a send on a space that a user agent implements takes no params")]
    ParamsUnsupportedOnAgentSpace,
    /// A receive with a query on a space that a user agent implements (P8, design v2 TR-2).
    #[error("a receive on a space that a user agent implements takes no query")]
    QuerySpecUnsupportedOnAgentSpace,
    /// A guard whose variables lie in two or more binds of a receive on a space that a user
    /// agent implements (P8, design v2 TR-4).
    #[error("the guard of a receive on a user agent reads the binders of two binds")]
    AgentGuardSpansJoin,
    /// A matcher state that prost cannot decode, because it is nested deeper than the recursion
    /// limit (P8, design v2 TR-5).
    #[error("the pattern of a receive on a user agent is nested too deeply")]
    AgentPatternTooDeep,
    /// A join whose channels route to more than one space, or to a space and the default
    /// space.
    #[error("a join reads from more than one space")]
    CrossSpaceJoin,
    /// The empty `Par` as a space reference.
    #[error("the space reference is empty")]
    EmptySpaceRef,
    /// A space reference under a bundle without the write flag: a space handle, or the
    /// reference of a user agent (P8, design v2 AG-4, which generalizes the code of P4).
    #[error("the space reference is not writable")]
    HandleNotWritable,
    /// A Reified id that is not a space handle, as a space reference.
    #[error("the value is not a space reference")]
    NotASpaceRef,
}

impl ReifiedReduceError {
    /// The stable code of the error, the `<Code>` of `reified:<Code>:`.
    pub fn code(&self) -> &'static str {
        match self {
            ReifiedReduceError::Malformed(_) => "Malformed",
            ReifiedReduceError::ParamsUnsupported => "ParamsUnsupported",
            ReifiedReduceError::QuerySpecUnsupported => "QuerySpecUnsupported",
            ReifiedReduceError::PersistentFactoryCall => "PersistentFactoryCall",
            ReifiedReduceError::PersistentHandleCall => "PersistentHandleCall",
            ReifiedReduceError::PersistentOpCall => "PersistentOpCall",
            ReifiedReduceError::PersistentCapabilityCall => "PersistentCapabilityCall",
            ReifiedReduceError::PersistentSendOnAgentSpace => "PersistentSendOnAgentSpace",
            ReifiedReduceError::ParamsUnsupportedOnAgentSpace => "ParamsUnsupportedOnAgentSpace",
            ReifiedReduceError::QuerySpecUnsupportedOnAgentSpace => {
                "QuerySpecUnsupportedOnAgentSpace"
            }
            ReifiedReduceError::AgentGuardSpansJoin => "AgentGuardSpansJoin",
            ReifiedReduceError::AgentPatternTooDeep => "AgentPatternTooDeep",
            ReifiedReduceError::CrossSpaceJoin => "CrossSpaceJoin",
            ReifiedReduceError::EmptySpaceRef => "EmptySpaceRef",
            ReifiedReduceError::HandleNotWritable => "HandleNotWritable",
            ReifiedReduceError::NotASpaceRef => "NotASpaceRef",
        }
    }
}

impl ReifiedReduceError {
    /// True when a term can cause the error by itself (the user decision of 2026-10-25, as
    /// DR-128). Each code rejects a construct of the user's term, so each one is a user failure.
    /// The match names every variant, because no variant defaults to a user failure (DR-128).
    pub fn is_user_failure(&self) -> bool {
        match self {
            ReifiedReduceError::Malformed(_)
            | ReifiedReduceError::ParamsUnsupported
            | ReifiedReduceError::QuerySpecUnsupported
            | ReifiedReduceError::PersistentFactoryCall
            | ReifiedReduceError::PersistentHandleCall
            | ReifiedReduceError::PersistentOpCall
            | ReifiedReduceError::PersistentCapabilityCall
            | ReifiedReduceError::PersistentSendOnAgentSpace
            | ReifiedReduceError::ParamsUnsupportedOnAgentSpace
            | ReifiedReduceError::QuerySpecUnsupportedOnAgentSpace
            | ReifiedReduceError::AgentGuardSpansJoin
            | ReifiedReduceError::AgentPatternTooDeep
            | ReifiedReduceError::CrossSpaceJoin
            | ReifiedReduceError::EmptySpaceRef
            | ReifiedReduceError::HandleNotWritable
            | ReifiedReduceError::NotASpaceRef => true,
        }
    }
}

impl From<ReifiedReduceError> for InterpreterError {
    fn from(error: ReifiedReduceError) -> Self {
        match error.is_user_failure() {
            true => {
                InterpreterError::SpaceUserError(format!("reified:{}: {}", error.code(), error))
            }
            false => InterpreterError::ReduceError(format!("reified:{}: {}", error.code(), error)),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::rust::interpreter::spaces::errors::SpaceError;

    #[test]
    fn reducer_codes_are_distinct_and_disjoint_from_the_space_codes() {
        let errors = [
            ReifiedReduceError::Malformed(ReifiedDecodeError::NotSoleNew),
            ReifiedReduceError::ParamsUnsupported,
            ReifiedReduceError::QuerySpecUnsupported,
            ReifiedReduceError::PersistentFactoryCall,
            ReifiedReduceError::PersistentHandleCall,
            ReifiedReduceError::PersistentOpCall,
            ReifiedReduceError::PersistentCapabilityCall,
            ReifiedReduceError::PersistentSendOnAgentSpace,
            ReifiedReduceError::ParamsUnsupportedOnAgentSpace,
            ReifiedReduceError::QuerySpecUnsupportedOnAgentSpace,
            ReifiedReduceError::AgentGuardSpansJoin,
            ReifiedReduceError::AgentPatternTooDeep,
            ReifiedReduceError::CrossSpaceJoin,
            ReifiedReduceError::EmptySpaceRef,
            ReifiedReduceError::HandleNotWritable,
            ReifiedReduceError::NotASpaceRef,
        ];
        let codes: BTreeSet<&str> = errors.iter().map(ReifiedReduceError::code).collect();
        assert_eq!(codes.len(), errors.len());
        let space_codes: BTreeSet<&str> = [
            SpaceError::SpaceAlreadyExists,
            SpaceError::PositionalParamsUnsupported,
            SpaceError::DanglingHandle { space: [1; 32] },
            SpaceError::DanglingName { space: [1; 32] },
            SpaceError::CounterOverflow,
        ]
        .iter()
        .map(SpaceError::code)
        .collect();
        assert!(codes.is_disjoint(&space_codes));
        // The one shared code: an agent rejects a receive query with the code of the hook, so a
        // program sees one code wherever the query is rejected (decision 22, P5 design v3 S1a).
        assert_eq!(
            SpaceError::QuerySpecUnsupported.code(),
            ReifiedReduceError::QuerySpecUnsupported.code()
        );
        for error in errors {
            let code = error.code();
            assert!(error.is_user_failure(), "{code}");
            assert_eq!(
                InterpreterError::from(error.clone()),
                InterpreterError::SpaceUserError(format!("reified:{code}: {error}"))
            );
        }
    }
}
