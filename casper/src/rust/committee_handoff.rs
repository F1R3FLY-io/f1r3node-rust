//! Committee handoffs: members of the committee in force name the committee
//! that follows it, by root, in blocks whose finalized floor holds both; a
//! quorum of those blocks becomes a handoff record in PoS. PoS keeps the
//! previous, current and next committees fixed between epoch changes, so every
//! handoff of an epoch names the same root.

use std::collections::HashSet;

use models::rust::casper::protocol::casper_message::{
    BlockMessage, Bond, HandoffRecord, Statement,
};
use num_bigint::BigInt;
use prost::bytes::Bytes;
use rspace_plus_plus::rspace::history::Either;

use crate::rust::block_status::{BlockError, InvalidBlock, ValidBlock};
use crate::rust::errors::CasperError;
use crate::rust::finality::floor_context::FloorContext;
use crate::rust::rholang::runtime::Committee;
use crate::rust::safety::clique_oracle::{ft_decides_exact, FtThreshold};
use crate::rust::util::proto_util;
use crate::rust::util::rholang::runtime_manager::RuntimeManager;
use crate::rust::validate::Validate;
use crate::rust::ValidBlockProcessing;

/// The committees PoS holds at a finalized floor: of the floor's epoch, the
/// one before it and the one after it.
#[derive(Clone, Debug, PartialEq)]
pub struct FloorCommittees {
    pub epoch: i64,
    previous: Vec<Bond>,
    current: Vec<Bond>,
    next: Vec<Bond>,
}

impl FloorCommittees {
    pub fn epoch_of(floor_number: i64, epoch_length: i32) -> Result<i64, CasperError> {
        if epoch_length < 1 {
            return Err(CasperError::RuntimeError(format!(
                "epoch length {epoch_length} is not positive"
            )));
        }
        Ok(floor_number / i64::from(epoch_length))
    }

    pub async fn read(
        floor: &FloorContext,
        epoch_length: i32,
        runtime_manager: &RuntimeManager,
    ) -> Result<Self, CasperError> {
        let committee = |which| runtime_manager.committee(which, &floor.floor_state);
        Ok(Self {
            epoch: Self::epoch_of(floor.floor.block_number, epoch_length)?,
            previous: committee(Committee::Previous).await?,
            current: committee(Committee::Current).await?,
            next: committee(Committee::Next).await?,
        })
    }

    /// The committee of `epoch`, when this floor holds it.
    pub fn committee(&self, epoch: i64) -> Option<&[Bond]> {
        match epoch - self.epoch {
            -1 => Some(&self.previous),
            0 => Some(&self.current),
            1 => Some(&self.next),
            _ => None,
        }
    }

    /// The handoffs this floor calls for: of each epoch whose committee
    /// differs from the one before it. The floor's own epoch is included so a
    /// floor that passes a whole epoch at once still calls for its handoff.
    pub fn handoffs(&self) -> Vec<Statement> {
        [self.epoch, self.epoch + 1]
            .into_iter()
            .filter_map(|epoch| {
                let root = proto_util::bonds_root(self.committee(epoch)?);
                (root != proto_util::bonds_root(self.committee(epoch - 1)?)).then(|| {
                    Statement::CommitteeHandoff {
                        epoch,
                        committee_root: Bytes::copy_from_slice(&root),
                    }
                })
            })
            .collect()
    }
}

/// Whether `record` proves its committee: each commitment is a block its
/// sender signed carrying exactly the handoff of that committee, and the
/// distinct senders hold a finality quorum of `prior`, the committee before.
pub fn verify_record(
    record: &HandoffRecord,
    prior: &[Bond],
    threshold: FtThreshold,
) -> Result<(), String> {
    let handoff = Statement::CommitteeHandoff {
        epoch: record.epoch,
        committee_root: Bytes::copy_from_slice(&proto_util::bonds_root(&record.committee)),
    };
    let statements_root = proto_util::statements_root(std::slice::from_ref(&handoff));
    let mut signers = HashSet::new();
    let mut signed_stake = BigInt::from(0);
    for commitment in &record.commitments {
        if commitment.statements_root != statements_root {
            return Err("a commitment does not carry the record's handoff".to_string());
        }
        if !Validate::commitment_signature(commitment, &proto_util::commitment_hash(commitment)) {
            return Err("a commitment is not signed by its sender".to_string());
        }
        let stake = prior
            .iter()
            .find(|bond| bond.validator == commitment.sender)
            .ok_or("a commitment's sender is not in the committee before")?;
        if !signers.insert(commitment.sender.clone()) {
            return Err("two commitments have one sender".to_string());
        }
        signed_stake += stake.stake.to_bigint();
    }
    let total: BigInt = prior.iter().map(|bond| bond.stake.to_bigint()).sum();
    if ft_decides_exact(
        signed_stake.clone(),
        signed_stake,
        total,
        threshold.num,
        threshold.den,
        true,
    ) {
        Ok(())
    } else {
        Err("the signers do not hold a quorum of the committee before".to_string())
    }
}

/// A block carries at most one statement, a handoff its finalized floor calls
/// for, and at most one handoff record, one its floor holds both committees
/// of.
pub async fn validate_block(
    block: &BlockMessage,
    record: Option<&HandoffRecord>,
    floor: &FloorContext,
    epoch_length: i32,
    threshold: FtThreshold,
    runtime_manager: &RuntimeManager,
) -> ValidBlockProcessing {
    let invalid = || Either::Left(BlockError::Invalid(InvalidBlock::InvalidStatement));
    if block.body.statements.len() > 1 {
        return invalid();
    }
    let committees = match FloorCommittees::read(floor, epoch_length, runtime_manager).await {
        Ok(committees) => committees,
        Err(error) => return Either::Left(BlockError::from_validation_error(error)),
    };
    let handoffs = committees.handoffs();
    if block
        .body
        .statements
        .iter()
        .any(|statement| !handoffs.contains(statement))
    {
        return invalid();
    }
    if let Some(record) = record {
        let root = Bytes::copy_from_slice(&proto_util::bonds_root(&record.committee));
        let proven = handoffs.contains(&Statement::CommitteeHandoff {
            epoch: record.epoch,
            committee_root: root,
        }) && committees
            .committee(record.epoch - 1)
            .is_some_and(|prior| verify_record(record, prior, threshold).is_ok());
        if !proven {
            return invalid();
        }
    }
    Either::Right(ValidBlock::Valid)
}

#[cfg(test)]
mod tests {
    use crypto::rust::signatures::secp256k1::Secp256k1;
    use crypto::rust::signatures::signatures_alg::SignaturesAlg;
    use models::rust::block_implicits::get_random_block_default;

    use super::*;
    use crate::rust::validator_identity::ValidatorIdentity;

    fn identity() -> ValidatorIdentity {
        let (secret, _) = Secp256k1.new_key_pair();
        ValidatorIdentity::new(&secret)
    }

    fn bond(identity: &ValidatorIdentity, stake: u64) -> Bond {
        Bond {
            validator: identity.public_key.bytes.clone().into(),
            stake: stake.into(),
        }
    }

    fn handoff(epoch: i64, committee: &[Bond]) -> Statement {
        Statement::CommitteeHandoff {
            epoch,
            committee_root: Bytes::copy_from_slice(&proto_util::bonds_root(committee)),
        }
    }

    fn signed_handoff(
        signer: &ValidatorIdentity,
        statement: Statement,
    ) -> models::rust::casper::protocol::casper_message::BlockCommitment {
        let mut block = get_random_block_default();
        block.body.statements = vec![statement];
        proto_util::block_commitment(&signer.sign_block(&block))
    }

    #[test]
    fn a_record_holds_only_when_distinct_members_of_the_committee_before_hold_a_quorum() {
        let members = [identity(), identity(), identity()];
        let prior: Vec<Bond> = members.iter().map(|member| bond(member, 1)).collect();
        let committee = vec![bond(&identity(), 5)];
        let threshold = FtThreshold::from_ppm(100_000);
        let record = |commitments| HandoffRecord {
            epoch: 4,
            committee: committee.clone(),
            commitments,
        };
        let by = |signer: &ValidatorIdentity| signed_handoff(signer, handoff(4, &committee));

        assert_eq!(
            verify_record(
                &record(vec![by(&members[0]), by(&members[1])]),
                &prior,
                threshold
            ),
            Ok(())
        );
        assert!(verify_record(&record(vec![by(&members[0])]), &prior, threshold).is_err());
        assert!(verify_record(
            &record(vec![by(&members[0]), by(&members[0])]),
            &prior,
            threshold
        )
        .is_err());
        assert!(verify_record(
            &record(vec![by(&members[0]), by(&identity())]),
            &prior,
            threshold
        )
        .is_err());
        let other_committee = vec![bond(&identity(), 5)];
        assert!(verify_record(
            &record(vec![
                by(&members[0]),
                signed_handoff(&members[1], handoff(4, &other_committee))
            ]),
            &prior,
            threshold
        )
        .is_err());
    }

    #[test]
    fn a_floor_calls_for_the_handoff_of_each_changed_committee_it_holds() {
        let (a, b) = (vec![bond(&identity(), 1)], vec![bond(&identity(), 1)]);
        let floor = |previous: &Vec<Bond>, current: &Vec<Bond>, next: &Vec<Bond>| FloorCommittees {
            epoch: 5,
            previous: previous.clone(),
            current: current.clone(),
            next: next.clone(),
        };

        assert_eq!(floor(&a, &a, &a).handoffs(), vec![]);
        assert_eq!(floor(&a, &a, &b).handoffs(), vec![handoff(6, &b)]);
        assert_eq!(floor(&a, &b, &b).handoffs(), vec![handoff(5, &b)]);
    }
}
