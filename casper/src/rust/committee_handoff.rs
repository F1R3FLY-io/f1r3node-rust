//! Committee handoffs: members of a committee name the committee that follows
//! it, by root, in blocks whose finalized floor knows both; a quorum of those
//! blocks becomes a handoff record in PoS. PoS keeps each changed committee
//! until its handoff is recorded, and records are made oldest first, so a
//! handoff can be recorded however far the floor has moved on.

use std::collections::{BTreeMap, HashSet};

use block_storage::rust::key_value_block_store::KeyValueBlockStore;
use models::rust::block_hash::BlockHash;
use models::rust::casper::protocol::casper_message::{
    BlockMessage, Bond, HandoffRecord, Statement,
};
use num_bigint::BigInt;
use prost::bytes::Bytes;
use rspace_plus_plus::rspace::history::Either;
use shared::rust::store::key_value_store::MissingBlockContext;

use crate::rust::block_status::{BlockError, InvalidBlock, ValidBlock};
use crate::rust::casper::CasperShardConf;
use crate::rust::errors::CasperError;
use crate::rust::finality::floor_context::FloorContext;
use crate::rust::safety::clique_oracle::{ft_decides_exact, FtThreshold};
use crate::rust::util::proto_util;
use crate::rust::util::rholang::runtime_manager::RuntimeManager;
use crate::rust::validate::Validate;
use crate::rust::ValidBlockProcessing;

/// The committees PoS keeps at a finalized floor, by the first epoch each
/// serves: the latest recorded handoff's (epoch 0's before any), and each
/// later changed committee whose handoff is not recorded yet.
#[derive(Clone, Debug, PartialEq)]
pub struct FloorCommittees {
    pub epoch: i64,
    by_epoch: BTreeMap<i64, Vec<Bond>>,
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
        Ok(Self {
            epoch: Self::epoch_of(floor.floor.block_number, epoch_length)?,
            by_epoch: runtime_manager.committees(&floor.floor_state).await?,
        })
    }

    /// The committee serving `epoch`, for any epoch from the latest recorded
    /// handoff's on.
    pub fn committee(&self, epoch: i64) -> Option<&[Bond]> {
        self.by_epoch
            .range(..=epoch)
            .next_back()
            .map(|(_, committee)| committee.as_slice())
    }

    /// The changed epochs whose handoff is not recorded, oldest first. Records
    /// are made in this order, each weighed against the committee before.
    pub fn unrecorded(&self) -> impl Iterator<Item = i64> + '_ {
        self.by_epoch.keys().skip(1).copied()
    }

    /// The handoff of the committee that starts serving at `epoch`, while it
    /// is not recorded.
    pub fn handoff(&self, epoch: i64) -> Option<Statement> {
        self.unrecorded().find(|unrecorded| *unrecorded == epoch)?;
        Some(Statement::CommitteeHandoff {
            epoch,
            committee_root: Bytes::copy_from_slice(&proto_util::bonds_root(&self.by_epoch[&epoch])),
        })
    }
}

/// Whether `record` proves its committee: each commitment is a block its
/// sender signed carrying exactly the handoff of that committee, and the
/// distinct senders hold a finality quorum of `prior`, the committee before.
///
/// The quorum is weighed as finality weighs it: a member that genesis did not
/// bond counts only once it has been heard from. The record leaves a member
/// out only with proof, from every signer's justifications, that the signer
/// had not heard from it.
pub fn verify_record(
    record: &HandoffRecord,
    prior: &[Bond],
    genesis: &BlockMessage,
    threshold: FtThreshold,
) -> Result<(), String> {
    let handoff = Statement::CommitteeHandoff {
        epoch: record.epoch,
        committee_root: Bytes::copy_from_slice(&proto_util::bonds_root(&record.committee)),
    };
    let statements_root = proto_util::statements_root(std::slice::from_ref(&handoff));
    let mut unheard = HashSet::new();
    for left_out in &record.unheard {
        if !prior
            .iter()
            .any(|bond| bond.validator == left_out.validator)
        {
            return Err("an unheard validator is not in the committee before".to_string());
        }
        if genesis
            .body
            .state
            .bonds
            .iter()
            .any(|bond| bond.validator == left_out.validator)
        {
            return Err("genesis bonded an unheard validator, so it counts".to_string());
        }
        let proven = left_out.proofs.len() == record.commitments.len()
            && left_out
                .proofs
                .iter()
                .zip(&record.commitments)
                .all(|(proof, commitment)| {
                    proto_util::proves_unheard(
                        proof,
                        commitment,
                        &left_out.validator,
                        &genesis.block_hash,
                    )
                });
        if !proven {
            return Err("a signer had heard from a validator the record leaves out".to_string());
        }
        if !unheard.insert(left_out.validator.clone()) {
            return Err("the record leaves one validator out twice".to_string());
        }
    }
    let mut signers = HashSet::new();
    let mut signed_stake = BigInt::from(0);
    for commitment in &record.commitments {
        if commitment.statements_root != statements_root {
            return Err("a commitment does not carry the record's handoff".to_string());
        }
        if !Validate::commitment_signature(commitment, &proto_util::commitment_hash(commitment)) {
            return Err("a commitment is not signed by its sender".to_string());
        }
        if unheard.contains(&commitment.sender) {
            return Err("the record leaves out one of its signers".to_string());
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
    let total: BigInt = prior
        .iter()
        .filter(|bond| !unheard.contains(&bond.validator))
        .map(|bond| bond.stake.to_bigint())
        .sum();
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

/// A block carries at most one statement, the handoff of a committee its
/// finalized floor knows, and at most one handoff record, of the oldest
/// handoff its floor has not recorded.
pub async fn validate_block(
    block: &BlockMessage,
    record: Option<&HandoffRecord>,
    floor: &FloorContext,
    genesis_hash: &BlockHash,
    block_store: &KeyValueBlockStore,
    shard_conf: &CasperShardConf,
    runtime_manager: &RuntimeManager,
) -> ValidBlockProcessing {
    let invalid = || Either::Left(BlockError::Invalid(InvalidBlock::InvalidStatement));
    if block.body.statements.len() > 1 {
        return invalid();
    }
    let committees =
        match FloorCommittees::read(floor, shard_conf.epoch_length, runtime_manager).await {
            Ok(committees) => committees,
            Err(error) => return Either::Left(BlockError::from_validation_error(error)),
        };
    if block.body.statements.iter().any(|statement| {
        let Statement::CommitteeHandoff { epoch, .. } = statement;
        committees.handoff(*epoch).as_ref() != Some(statement)
    }) {
        return invalid();
    }
    if let Some(record) = record {
        let genesis = match block_store.get(genesis_hash) {
            Ok(Some(genesis)) => genesis,
            Ok(None) => {
                return Either::Left(BlockError::from_validation_error(
                    CasperError::BlockNotHeld(
                        genesis_hash.clone(),
                        MissingBlockContext::new("committee handoff record genesis"),
                    ),
                ))
            }
            Err(error) => {
                return Either::Left(BlockError::from_validation_error(CasperError::from(error)))
            }
        };
        let threshold = FtThreshold::from_ppm(shard_conf.fault_tolerance_threshold_ppm);
        let root = Bytes::copy_from_slice(&proto_util::bonds_root(&record.committee));
        let proven = committees.unrecorded().next() == Some(record.epoch)
            && committees.handoff(record.epoch)
                == Some(Statement::CommitteeHandoff {
                    epoch: record.epoch,
                    committee_root: root,
                })
            && committees
                .committee(record.epoch - 1)
                .is_some_and(|prior| verify_record(record, prior, &genesis, threshold).is_ok());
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
    use models::rust::block_hash::BlockHash;
    use models::rust::block_implicits::get_random_block_default;
    use models::rust::casper::protocol::casper_message::{BlockCommitment, Justification, Unheard};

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

    fn handoff_block(
        signer: &ValidatorIdentity,
        statement: Statement,
        justifications: Vec<Justification>,
    ) -> BlockMessage {
        let mut block = get_random_block_default();
        block.body.statements = vec![statement];
        block.justifications = justifications;
        signer.sign_block(&block)
    }

    fn signed_handoff(signer: &ValidatorIdentity, statement: Statement) -> BlockCommitment {
        proto_util::block_commitment(&handoff_block(signer, statement, Vec::new()))
    }

    fn genesis_bonding(bonds: Vec<Bond>) -> BlockMessage {
        let mut genesis = get_random_block_default();
        genesis.body.state.bonds = bonds;
        genesis
    }

    fn justification(of: &ValidatorIdentity, latest: &BlockHash) -> Justification {
        Justification {
            validator: of.public_key.bytes.clone().into(),
            latest_block_hash: latest.clone(),
        }
    }

    #[test]
    fn a_record_holds_only_when_distinct_members_of_the_committee_before_hold_a_quorum() {
        let members = [identity(), identity(), identity()];
        let prior: Vec<Bond> = members.iter().map(|member| bond(member, 1)).collect();
        let genesis = genesis_bonding(prior.clone());
        let committee = vec![bond(&identity(), 5)];
        let threshold = FtThreshold::from_ppm(100_000);
        let record = |commitments| HandoffRecord {
            epoch: 4,
            committee: committee.clone(),
            commitments,
            unheard: Vec::new(),
        };
        let by = |signer: &ValidatorIdentity| signed_handoff(signer, handoff(4, &committee));

        assert_eq!(
            verify_record(
                &record(vec![by(&members[0]), by(&members[1])]),
                &prior,
                &genesis,
                threshold
            ),
            Ok(())
        );
        assert!(
            verify_record(&record(vec![by(&members[0])]), &prior, &genesis, threshold).is_err()
        );
        assert!(verify_record(
            &record(vec![by(&members[0]), by(&members[0])]),
            &prior,
            &genesis,
            threshold
        )
        .is_err());
        assert!(verify_record(
            &record(vec![by(&members[0]), by(&identity())]),
            &prior,
            &genesis,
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
            &genesis,
            threshold
        )
        .is_err());
    }

    /// Genesis bonded `a`, `b` and `c`; `newcomer` bonded later with more
    /// stake than all three. `a` and `b` sign. Finality counts the newcomer
    /// only once heard from, and so does the record.
    #[test]
    fn a_record_weighs_only_the_newcomers_its_signers_heard_from() {
        let (a, b, c, newcomer) = (identity(), identity(), identity(), identity());
        let genesis = genesis_bonding(vec![bond(&a, 1), bond(&b, 1), bond(&c, 1)]);
        let prior = vec![bond(&a, 1), bond(&b, 1), bond(&c, 1), bond(&newcomer, 10)];
        let committee = vec![bond(&identity(), 5)];
        let threshold = FtThreshold::from_ppm(100_000);
        let seen: BlockHash = vec![7; 32].into();
        let view = |heard_newcomer: bool| {
            let mut justifications = vec![justification(&a, &seen), justification(&b, &seen)];
            if heard_newcomer {
                justifications.push(justification(&newcomer, &seen));
            }
            justifications
        };
        let left_out = |who: &ValidatorIdentity, blocks: &[&BlockMessage]| Unheard {
            validator: who.public_key.bytes.clone().into(),
            proofs: blocks
                .iter()
                .map(|block| {
                    proto_util::unheard_proof(block, &who.public_key.bytes, &genesis.block_hash)
                        .expect("the signer had not heard from it")
                })
                .collect(),
        };
        let record = |blocks: &[&BlockMessage], unheard| HandoffRecord {
            epoch: 4,
            committee: committee.clone(),
            commitments: blocks
                .iter()
                .map(|b| proto_util::block_commitment(b))
                .collect(),
            unheard,
        };
        let by_a = handoff_block(&a, handoff(4, &committee), view(false));
        let by_b = handoff_block(&b, handoff(4, &committee), view(false));
        let signers = [&by_a, &by_b];

        assert!(
            verify_record(&record(&signers, Vec::new()), &prior, &genesis, threshold).is_err(),
            "counting the silent newcomer, two of thirteen is no quorum"
        );
        assert_eq!(
            verify_record(
                &record(&signers, vec![left_out(&newcomer, &signers)]),
                &prior,
                &genesis,
                threshold
            ),
            Ok(()),
            "left out with proof, two of three is a quorum"
        );
        assert!(
            verify_record(
                &record(&signers, vec![
                    left_out(&newcomer, &signers),
                    left_out(&c, &signers)
                ]),
                &prior,
                &genesis,
                threshold
            )
            .is_err(),
            "a validator genesis bonded always counts"
        );

        let heard_by_b = handoff_block(&b, handoff(4, &committee), view(true));
        assert_eq!(
            proto_util::unheard_proof(&heard_by_b, &newcomer.public_key.bytes, &genesis.block_hash),
            None
        );
        let borrowed = left_out(&newcomer, &[&by_a, &by_a]);
        assert!(
            verify_record(
                &record(&[&by_a, &heard_by_b], vec![borrowed]),
                &prior,
                &genesis,
                threshold
            )
            .is_err(),
            "one signer that heard from the newcomer keeps it in"
        );
    }

    /// `b`, serving from epoch 2, is the latest recorded handoff's committee;
    /// `c` from epoch 6 and `d` from epoch 9 wait for their records.
    #[test]
    fn a_floor_knows_each_committee_by_epoch_and_the_handoffs_left_to_record() {
        let [b, c, d] = [(); 3].map(|_| vec![bond(&identity(), 1)]);
        let floor = FloorCommittees {
            epoch: 8,
            by_epoch: BTreeMap::from([(2, b.clone()), (6, c.clone()), (9, d.clone())]),
        };

        assert_eq!(floor.committee(5), Some(b.as_slice()));
        assert_eq!(floor.committee(8), Some(c.as_slice()));
        assert_eq!(floor.committee(9), Some(d.as_slice()));
        assert_eq!(floor.unrecorded().collect::<Vec<_>>(), vec![6, 9]);
        assert_eq!(
            floor.handoff(2),
            None,
            "a recorded handoff is not made again"
        );
        assert_eq!(floor.handoff(7), None, "epoch 7 kept its committee");
        assert_eq!(floor.handoff(9), Some(handoff(9, &d)));
    }
}
