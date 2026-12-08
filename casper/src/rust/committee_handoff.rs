//! Committee handoffs: a member of the current committee names the next
//! committee, by root, in a block whose finalized floor holds both. PoS keeps
//! both committees fixed between epoch changes, so every handoff of an epoch
//! names the same root.

use models::rust::casper::protocol::casper_message::{BlockMessage, Statement};
use prost::bytes::Bytes;
use rspace_plus_plus::rspace::history::Either;

use crate::rust::block_status::{BlockError, InvalidBlock, ValidBlock};
use crate::rust::errors::CasperError;
use crate::rust::finality::floor_context::FloorContext;
use crate::rust::rholang::runtime::Committee;
use crate::rust::util::proto_util;
use crate::rust::util::rholang::runtime_manager::RuntimeManager;
use crate::rust::ValidBlockProcessing;

/// The epoch a block whose finalized floor is block `floor_number` hands the
/// committee off to: the epoch after the floor's.
pub fn handoff_epoch(floor_number: i64, epoch_length: i32) -> Result<i64, CasperError> {
    if epoch_length < 1 {
        return Err(CasperError::RuntimeError(format!(
            "epoch length {epoch_length} is not positive"
        )));
    }
    Ok(floor_number / i64::from(epoch_length) + 1)
}

/// The handoff for `epoch` the committees at `floor_state` call for: none
/// when the next committee is the current one.
pub async fn handoff_statement(
    epoch: i64,
    floor_state: &Bytes,
    runtime_manager: &RuntimeManager,
) -> Result<Option<Statement>, CasperError> {
    let current = runtime_manager
        .committee(Committee::Current, floor_state)
        .await?;
    let next = runtime_manager
        .committee(Committee::Next, floor_state)
        .await?;
    let next_root = proto_util::bonds_root(&next);
    if proto_util::bonds_root(&current) == next_root {
        return Ok(None);
    }
    Ok(Some(Statement::CommitteeHandoff {
        epoch,
        committee_root: Bytes::copy_from_slice(&next_root),
    }))
}

/// A block carries at most one statement, and a handoff must be the one its
/// finalized floor calls for.
pub async fn validate_statements(
    block: &BlockMessage,
    floor: &FloorContext,
    epoch_length: i32,
    runtime_manager: &RuntimeManager,
) -> ValidBlockProcessing {
    let invalid = || Either::Left(BlockError::Invalid(InvalidBlock::InvalidStatement));
    let statement = match block.body.statements.as_slice() {
        [] => return Either::Right(ValidBlock::Valid),
        [statement] => statement,
        _ => return invalid(),
    };
    let owed = match handoff_epoch(floor.floor.block_number, epoch_length) {
        Ok(epoch) => handoff_statement(epoch, &floor.floor_state, runtime_manager).await,
        Err(error) => Err(error),
    };
    match owed {
        Ok(Some(owed)) if owed == *statement => Either::Right(ValidBlock::Valid),
        Ok(_) => invalid(),
        Err(error) => Either::Left(BlockError::from_validation_error(error)),
    }
}
